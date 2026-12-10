//! Robustness of the readers a shared appearance can reach, on hostile bytes (docs/tech/skin-share.md, "Audit of the readers").
//!
//! The corpus is derived at run time from the game files of the local packs (`packs/*/game`, git-ignored; nothing of them is in the
//! repository): real files of every type, cut at useful boundaries, with size / count / offset fields set to 0, 0xFFFFFFFF and the
//! neighbours of the bounds, and seeded random bytes. A reader must answer with an error: never a panic, a hang or a huge allocation
//! (the allocator below refuses any single request over `ALLOC_CAP`, which aborts the process and fails the test loudly). Without
//! the packs, the file tests return at once; the synthetic ones always run.

use std::alloc::{GlobalAlloc, Layout, System};
use std::path::{Path, PathBuf};
use std::time::Duration;

use xivsim_xivformats::robust::{exercise, sweep, Report};

/// The biggest single allocation a reader may ask for in these tests (the largest decoded texture of a shared file is 64 MiB).
const ALLOC_CAP: usize = 256 << 20;

struct Capped;

unsafe impl GlobalAlloc for Capped {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if l.size() > ALLOC_CAP {
            return std::ptr::null_mut();
        }
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if l.size() > ALLOC_CAP {
            return std::ptr::null_mut();
        }
        System.alloc_zeroed(l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if n > ALLOC_CAP {
            return std::ptr::null_mut();
        }
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static A: Capped = Capped;

/// A variant must not take longer than this (debug build).
const SLOWEST: Duration = Duration::from_secs(3);

fn packs() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let Ok(rd) = std::fs::read_dir(&root) else { return Vec::new() };
    rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

fn walk(dir: &Path, ext: &str, out: &mut Vec<(u64, PathBuf)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            if let Ok(m) = e.metadata() {
                out.push((m.len(), p));
            }
        }
    }
}

/// Real files of one type: the smallest above 64 bytes, a middle one, and the largest under `max` bytes.
fn corpus(ext: &str, max: u64) -> Vec<(String, Vec<u8>)> {
    let mut all = Vec::new();
    for p in packs() {
        for sub in ["game/chara", "game/common", "players"] {
            walk(&p.join(sub), ext, &mut all);
        }
    }
    all.retain(|(n, _)| *n > 64 && *n <= max);
    all.sort();
    all.dedup_by_key(|(n, _)| *n);
    let mut pick = Vec::new();
    for i in [0, all.len() / 4, all.len() / 2, all.len() * 3 / 4, all.len().wrapping_sub(1)] {
        if let Some(x) = all.get(i) {
            if !pick.iter().any(|y: &&(u64, PathBuf)| y.1 == x.1) {
                pick.push(x);
            }
        }
    }
    pick.into_iter().filter_map(|(_, p)| Some((p.file_name()?.to_string_lossy().into_owned(), std::fs::read(p).ok()?))).collect()
}

fn check(ext: &str, name: &str, r: Report) {
    let bad: Vec<String> = r.findings.iter().map(|f| format!("  {} -> {}", f.what, f.panic)).collect();
    assert!(bad.is_empty(), "{ext} {name}: {} variants, panics:\n{}", r.variants, bad.join("\n"));
    assert!(r.slowest.1 < SLOWEST, "{ext} {name}: {} took {:?}", r.slowest.0, r.slowest.1);
}

fn run_ext(ext: &str, max: u64, zone: usize, random: usize) {
    let files = corpus(ext, max);
    if files.is_empty() {
        eprintln!("robust: no {ext} file in the local packs, skipped");
        return;
    }
    for (i, (name, bytes)) in files.iter().enumerate() {
        check(ext, name, sweep(ext, bytes, 0x5EED_0000 + i as u64, zone, random));
    }
}

macro_rules! file_test {
    ($name:ident, $ext:expr, $max:expr, $zone:expr, $random:expr) => {
        #[test]
        fn $name() {
            run_ext($ext, $max, $zone, $random);
        }
    };
}

file_test!(tex_files, "tex", 2 << 20, 128, 800);
file_test!(mdl_files, "mdl", 1 << 20, 1536, 1500);
file_test!(mtrl_files, "mtrl", 1 << 20, 3000, 3000);
file_test!(sklb_files, "sklb", 2 << 20, 1024, 3000);
file_test!(pap_files, "pap", 64 << 10, 768, 1500);
file_test!(imc_files, "imc", 1 << 20, 1024, 2000);
file_test!(eid_files, "eid", 1 << 20, 1024, 2000);
file_test!(eqp_files, "eqp", 1 << 20, 256, 1000);
file_test!(est_files, "est", 1 << 20, 256, 1000);
file_test!(cmp_files, "cmp", 2 << 20, 256, 1000);
file_test!(stm_files, "stm", 2 << 20, 1024, 2000);
file_test!(pbd_files, "pbd", 2 << 20, 1024, 2000);
file_test!(atch_files, "atch", 2 << 20, 1024, 2000);
file_test!(wtd_files, "wtd", 1 << 20, 1024, 2000);

// ---- headers written by hand to hit the exact defects found (each one was a hang, an abort or a panic before the audit)

#[test]
fn hostile_headers_by_hand() {
    use std::time::Instant;
    let t0 = Instant::now();
    // tex: 65535 x 65535 in every format code, 13 mips, no data: the sizes overflow 32 bits, the levels name the same bytes
    for code in [0x1130u32, 0x1131, 0x1440, 0x1441, 0x1450, 0x1451, 0x1460, 0x2220, 0x2460, 0x3420, 0x3430, 0x3431, 0x6120, 0x6330, 0x6432, 0x6540] {
        for (w, h, d) in [(65535u16, 65535u16, 1u16), (65535, 65535, 65535), (1, 65535, 255), (4, 4, 65535)] {
            let mut b = vec![0u8; 80 + 64];
            b[4..8].copy_from_slice(&code.to_le_bytes());
            b[8..10].copy_from_slice(&w.to_le_bytes());
            b[10..12].copy_from_slice(&h.to_le_bytes());
            b[12..14].copy_from_slice(&d.to_le_bytes());
            b[14] = 13;
            b[15] = 255;
            for i in 0..13 {
                b[28 + 4 * i..32 + 4 * i].copy_from_slice(&80u32.to_le_bytes());
            }
            exercise("tex", &b);
        }
    }
    // atch: 65535 entries of 65535 states
    let mut atch = vec![0xFFu8; 4];
    atch.extend(vec![0u8; 40]);
    exercise("atch", &atch);
    assert!(xivsim_xivformats::weapon::AttachTable::parse(&atch).is_err());
    // stm: 65535 templates of 5 columns that all point at the same bytes
    let mut stm = vec![b'M', b'S', 1, 0, 0xFF, 0xFF, 3, 2];
    stm.extend(vec![0u8; 8 * 65535]);
    exercise("stm", &stm);
    let mut stm2 = vec![b'M', b'S', 1, 0, 0xFF, 0xFF, 255, 255]; // 65535 x 510 column ends: more than the file holds
    stm2.extend(vec![0u8; 8 * 65535]);
    assert!(xivsim_xivformats::stm::StmFile::parse(&stm2).is_err());
    // eid / imc / est / eqp / cmp / pbd: counts at the extremes with no room behind them
    for ext in ["eid", "imc", "est", "eqp", "cmp", "pbd", "wtd", "mtrl", "mdl", "sklb", "pap"] {
        for head in [&[0xFFu8; 64][..], &[0u8; 64][..], b"die\0 \xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF"] {
            exercise(ext, head);
        }
    }
    assert!(t0.elapsed() < Duration::from_secs(20), "{:?}", t0.elapsed());
}

// ---- glTF: a valid skin-shaped .glb, its JSON mutated field by field

fn glb_from(doc: &serde_json::Value, bin: &[u8]) -> Vec<u8> {
    let mut js = serde_json::to_vec(doc).unwrap();
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let mut bin = bin.to_vec();
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + js.len() + 8 + bin.len();
    let mut o = b"glTF".to_vec();
    o.extend_from_slice(&2u32.to_le_bytes());
    o.extend_from_slice(&(total as u32).to_le_bytes());
    o.extend_from_slice(&(js.len() as u32).to_le_bytes());
    o.extend_from_slice(b"JSON");
    o.extend_from_slice(&js);
    o.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    o.extend_from_slice(b"BIN\0");
    o.extend_from_slice(&bin);
    o
}

/// One skinned triangle with every accessor kind the player loader reads, one sparse accessor, and the usual node / skin / material tables.
fn skin_glb_doc() -> (serde_json::Value, Vec<u8>) {
    use serde_json::json;
    let mut bin = Vec::new();
    for f in [0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&f.to_le_bytes()); // positions 0..36
    }
    for i in [0u16, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes()); // indices 36..42
    }
    bin.extend_from_slice(&[0, 0]); // 42..44
    for _ in 0..3 {
        for f in [1f32, 0.0, 0.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes()); // weights 44..92
        }
    }
    bin.extend_from_slice(&[0u8; 12]); // joints (u8 x 4 per vertex) 92..104
    for f in [1f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0] {
        bin.extend_from_slice(&f.to_le_bytes()); // inverse bind matrix 104..168
    }
    bin.extend_from_slice(&[1, 0, 0, 0]); // sparse indices 168..172 (u32)
    for f in [5f32, 5.0, 5.0] {
        bin.extend_from_slice(&f.to_le_bytes()); // sparse values 172..184
    }
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [{"name": "root", "children": [2]}, {"name": "m", "mesh": 0, "skin": 0}, {"name": "j", "translation": [0, 1, 0]}],
        "skins": [{"joints": [2], "skeleton": 2, "inverseBindMatrices": 4}],
        "meshes": [{"name": "m", "primitives": [{"attributes": {"POSITION": 0, "WEIGHTS_0": 2, "JOINTS_0": 3}, "indices": 1, "material": 0, "mode": 4}]}],
        "materials": [{"name": "0_x", "extras": {"ShaderPackage": "xivsim_generic", "g_SamplerDiffuse_PngCachePath": "skinfit/X/tex00.png"}}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC4"},
            {"bufferView": 3, "componentType": 5121, "count": 3, "type": "VEC4"},
            {"bufferView": 4, "componentType": 5126, "count": 1, "type": "MAT4"},
            {"componentType": 5126, "count": 3, "type": "VEC3", "sparse": {"count": 1, "indices": {"bufferView": 5, "componentType": 5125}, "values": {"bufferView": 6}}}
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 6},
            {"buffer": 0, "byteOffset": 44, "byteLength": 48, "byteStride": 16}, {"buffer": 0, "byteOffset": 92, "byteLength": 12},
            {"buffer": 0, "byteOffset": 104, "byteLength": 64}, {"buffer": 0, "byteOffset": 168, "byteLength": 4},
            {"buffer": 0, "byteOffset": 172, "byteLength": 12}
        ],
        "buffers": [{"byteLength": 184}],
    });
    (doc, bin)
}

fn json_leaves(v: &serde_json::Value, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, x) in m {
                path.push(k.clone());
                json_leaves(x, path, out);
                path.pop();
            }
        }
        serde_json::Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                path.push(i.to_string());
                json_leaves(x, path, out);
                path.pop();
            }
        }
        serde_json::Value::Number(_) => out.push(path.clone()),
        _ => {}
    }
}

#[test]
fn glb_fields_cuts_and_noise() {
    use serde_json::json;
    let (doc, bin) = skin_glb_doc();
    let good = glb_from(&doc, &bin);
    let none = |u: &str| Err(xivsim_xivformats::FormatError::NotFound(u.to_string()));
    let g = xivsim_xivformats::gltf::Gltf::from_glb(&good, &none).expect("the sample is valid");
    assert_eq!(g.accessor(5).unwrap().vec3()[1], [5.0, 5.0, 5.0], "the sample reads as built");
    assert_eq!(g.indices(&g.primitives(0).unwrap()[0]).unwrap(), vec![0, 1, 2]);
    // every number of the JSON, set to the values that break sizes and indices
    let mut leaves = Vec::new();
    json_leaves(&doc, &mut Vec::new(), &mut leaves);
    let mut n = 0;
    for leaf in &leaves {
        for v in [json!(0), json!(1), json!(2), json!(3), json!(4294967295u64), json!(4294967296u64), json!(18446744073709551615u64), json!(9007199254740993u64), json!(-1), json!(1.5), json!(1e300)] {
            let mut d = doc.clone();
            let mut at = &mut d;
            for k in leaf {
                at = if let Ok(i) = k.parse::<usize>() { if at.is_array() { &mut at[i] } else { &mut at[k.as_str()] } } else { &mut at[k.as_str()] };
            }
            *at = v;
            exercise("glb", &glb_from(&d, &bin));
            n += 1;
        }
    }
    assert!(n > 500, "{n} variants");
    // cut at every byte, and noise
    for c in 0..good.len() {
        exercise("glb", &good[..c]);
    }
    let mut rng = xivsim_xivformats::robust::Rng(0x61B);
    for _ in 0..3000 {
        let mut b = good.clone();
        for _ in 0..1 + rng.below(4) {
            let at = rng.below(b.len());
            b[at] = rng.next_u64() as u8;
        }
        exercise("glb", &b);
    }
    // a chunk length at the edge of u32
    let mut b = good.clone();
    b[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    exercise("glb", &b);
    // an accessor that asks for 4 billion zeros
    let mut d = doc.clone();
    d["accessors"][5]["count"] = json!(4_000_000_000u64);
    d["accessors"][5]["sparse"] = serde_json::Value::Null;
    exercise("glb", &glb_from(&d, &bin));
}

/// Random bytes behind each type's magic number, and nothing but the magic: the shortest paths into every reader.
#[test]
fn magic_and_noise_for_every_type() {
    let magics: [(&str, &[u8]); 14] = [
        ("mdl", &[6, 0, 0, 1]),
        ("mtrl", &[0, 0, 3, 1]),
        ("tex", &[0, 0, 0, 0]),
        ("sklb", b"blks"),
        ("pap", b"pap "),
        ("imc", &[]),
        ("eid", b"die\0"),
        ("atch", &[]),
        ("wtd", &[]),
        ("pbd", &[]),
        ("cmp", &[]),
        ("eqp", &[]),
        ("est", &[]),
        ("stm", b"MS"),
    ];
    let mut rng = xivsim_xivformats::robust::Rng(0xC0FFEE);
    for (ext, magic) in magics {
        for round in 0..400 {
            let n = rng.below(if round % 10 == 0 { 70_000 } else { 600 });
            let mut b = magic.to_vec();
            b.extend((0..n).map(|_| if rng.below(4) == 0 { 0xFF } else { rng.next_u64() as u8 }));
            exercise(ext, &b);
            exercise(ext, &vec![0u8; n]);
            exercise(ext, &vec![0xFFu8; n]);
        }
    }
}
