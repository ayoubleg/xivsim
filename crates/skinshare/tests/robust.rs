//! Hostile bytes into the checks of a received converted skin (`skinprofile::check_skin_file`: glb, png, json, toml): cuts at every
//! boundary, fields of the headers set to the extremes, seeded random bytes. A check answers with a verdict; it never panics, never
//! runs long. The files are built here (nothing of the game or of a player's skin is read).

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use xivsim_skinshare::skinprofile::{check_skin_file, png_crc, SkinContext};
use xivsim_skinshare::Hash;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const GLB: &str = "X.glb";
const TEX: &str = "cache/skinfit/X/tex00.png";
const BLOB: &str = "X_blob.json";
const SNIPPET: &str = "index-snippet.toml";

fn ctx() -> SkinContext {
    SkinContext::new([GLB, TEX, BLOB, "report.json", SNIPPET])
}

/// Runs the check and returns how long it took; a panic fails the test with the description of the variant.
fn check(path: &str, bytes: &[u8], what: &str) -> bool {
    let t0 = Instant::now();
    let r = std::panic::catch_unwind(|| check_skin_file(path, bytes.len() as u32, &Hash::of(bytes), bytes, &ctx()));
    let dt = t0.elapsed();
    assert!(dt < Duration::from_secs(2), "{path} {what}: {dt:?}");
    match r {
        Ok(v) => matches!(v, xivsim_skinshare::guard::Verdict::Ok),
        Err(_) => panic!("{path} {what}: the check panicked"),
    }
}

fn png(w: u32, h: u32, idat: &[u8]) -> Vec<u8> {
    let mut o = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |ty: &[u8; 4], data: &[u8]| {
        o.extend_from_slice(&(data.len() as u32).to_be_bytes());
        o.extend_from_slice(ty);
        o.extend_from_slice(data);
        o.extend_from_slice(&png_crc(&[ty, data]).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", idat);
    chunk(b"IEND", &[]);
    o
}

fn glb_from(doc: &Value, bin: &[u8]) -> Vec<u8> {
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

fn skin_doc() -> (Value, Vec<u8>) {
    let mut bin = Vec::new();
    for f in [0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    for i in [0u32, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let doc = json!({
        "asset": {"version": "2.0", "generator": "xivsim-skinfit"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [{"name": "Character-x", "children": [2]}, {"name": "m", "mesh": 0, "skin": 0}, {"name": "j_kosi"}],
        "skins": [{"joints": [2], "skeleton": 2}],
        "meshes": [{"name": "m", "primitives": [{"attributes": {"POSITION": 0}, "indices": 1, "material": 0, "mode": 4}]}],
        "materials": [{"name": "0_x", "extras": {"ShaderPackage": "xivsim_generic", "Material": "skinfit/X/0_x", "g_SamplerDiffuse_PngCachePath": "skinfit/X/tex00.png", "RenderBackfaces": true}}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}, {"bufferView": 1, "componentType": 5125, "count": 3, "type": "SCALAR"}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962}, {"buffer": 0, "byteOffset": 36, "byteLength": 12, "target": 34963}],
        "buffers": [{"byteLength": 48}],
    });
    (doc, bin)
}

fn leaves(v: &Value, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                path.push(k.clone());
                leaves(x, path, out);
                path.pop();
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                path.push(i.to_string());
                leaves(x, path, out);
                path.pop();
            }
        }
        Value::Number(_) => out.push(path.clone()),
        _ => {}
    }
}

#[test]
fn glb_every_number_every_cut_and_noise() {
    let (doc, bin) = skin_doc();
    let good = glb_from(&doc, &bin);
    assert!(check(GLB, &good, "the sample"), "the sample must pass");
    let mut ls = Vec::new();
    leaves(&doc, &mut Vec::new(), &mut ls);
    for leaf in &ls {
        for v in [json!(0), json!(1), json!(2), json!(4294967295u64), json!(4294967296u64), json!(18446744073709551615u64), json!(-1), json!(1.5), json!(1e300)] {
            let mut d = doc.clone();
            let mut at = &mut d;
            for k in leaf {
                at = if at.is_array() { &mut at[k.parse::<usize>().unwrap()] } else { &mut at[k.as_str()] };
            }
            *at = v.clone();
            check(GLB, &glb_from(&d, &bin), &format!("{leaf:?} = {v}"));
        }
    }
    for c in 0..good.len() {
        check(GLB, &good[..c], &format!("cut at {c}"));
    }
    // the container fields: total length, chunk lengths and types
    for o in (8..good.len().min(48)).step_by(4) {
        for v in [0u32, 1, 3, 0x7FFF_FFFF, 0xFFFF_FFFF, good.len() as u32, good.len() as u32 + 1] {
            let mut b = good.clone();
            b[o..o + 4].copy_from_slice(&v.to_le_bytes());
            check(GLB, &b, &format!("u32 at {o} = {v:#x}"));
        }
    }
    let mut rng = Rng(0x61B);
    for i in 0..4000 {
        let mut b = good.clone();
        for _ in 0..1 + rng.below(5) {
            let at = rng.below(b.len());
            b[at] = rng.next() as u8;
        }
        check(GLB, &b, &format!("noise #{i}"));
    }
}

#[test]
fn png_header_fields_cuts_and_noise() {
    let good = png(16, 16, &[1, 2, 3, 4, 5, 6, 7, 8]);
    for c in 0..good.len() {
        check(TEX, &good[..c], &format!("cut at {c}"));
    }
    for (w, h) in [(0, 0), (0, 16), (16, 0), (1, 1), (8192, 8192), (8193, 1), (4096, 4096), (4097, 4096), (u32::MAX, 1), (1, u32::MAX), (u32::MAX, u32::MAX), (0x8000_0000, 2)] {
        check(TEX, &png(w, h, &[1, 2, 3, 4]), &format!("{w}x{h}"));
    }
    // IHDR depth / colour type / interlace, and a large IDAT length
    for o in 8 + 8 + 8..8 + 8 + 13 {
        for v in [0u8, 1, 2, 3, 4, 6, 7, 8, 16, 255] {
            let mut b = good.clone();
            b[o] = v;
            check(TEX, &b, &format!("IHDR byte {o} = {v}"));
        }
    }
    for v in [0u32, 1, 0x7FFF_FFFF, 0xFFFF_FFFF] {
        let mut b = good.clone();
        let at = 8 + 13 + 12; // the length of the IDAT chunk
        b[at..at + 4].copy_from_slice(&v.to_be_bytes());
        check(TEX, &b, &format!("IDAT length {v:#x}"));
    }
    let mut rng = Rng(0x9E6);
    for i in 0..3000 {
        let mut b = good.clone();
        for _ in 0..1 + rng.below(4) {
            let at = rng.below(b.len());
            b[at] = rng.next() as u8;
        }
        check(TEX, &b, &format!("noise #{i}"));
    }
}

#[test]
fn json_and_toml_noise_depth_and_size() {
    let blob = json!({"GenderRace": 801, "Skeleton": {"Transform": {}}, "Models": [], "Attaches": [], "SharingAllowed": true}).to_string();
    let snippet = "[player.\"x\"]\nfolder = \"players/x\"\nrace = \"c0801\"\ngender_race = \"801\"\nsource = \"X\"\nweapon_sets = [1, 2]\n";
    assert!(check(BLOB, blob.as_bytes(), "the sample"));
    assert!(check(SNIPPET, snippet.as_bytes(), "the sample"));
    for (path, good) in [(BLOB, blob.as_bytes()), (SNIPPET, snippet.as_bytes())] {
        for c in 0..good.len() {
            check(path, &good[..c], &format!("cut at {c}"));
        }
        let mut rng = Rng(0x7501);
        for i in 0..4000 {
            let mut b = good.to_vec();
            for _ in 0..1 + rng.below(4) {
                let at = rng.below(b.len());
                b[at] = rng.next() as u8;
            }
            check(path, &b, &format!("noise #{i}"));
        }
    }
    // nesting far past the parsers' recursion limits, wide arrays, huge numbers, a million keys
    let deep = format!("{}1{}", "[".repeat(100_000), "]".repeat(100_000));
    check(BLOB, deep.as_bytes(), "100000 nested arrays");
    let deep_obj = format!("{}1{}", "{\"a\":".repeat(100_000), "}".repeat(100_000));
    check(BLOB, deep_obj.as_bytes(), "100000 nested objects");
    check(SNIPPET, format!("{}1{}", "a=[".repeat(1), "]").as_bytes(), "one array");
    check(SNIPPET, format!("x = {}1{}", "[".repeat(50_000), "]".repeat(50_000)).as_bytes(), "50000 nested toml arrays");
    check(SNIPPET, format!("{}", "[a]\n".repeat(50_000)).as_bytes(), "50000 repeated tables");
    check(BLOB, format!("[{}]", "1,".repeat(500_000) + "1").as_bytes(), "500000 numbers");
    check(BLOB, format!("{{{}}}", (0..100_000).map(|i| format!("\"k{i}\":1")).collect::<Vec<_>>().join(",")).as_bytes(), "100000 keys");
    check(BLOB, format!("[{}]", "1e999999999,".repeat(1000) + "1").as_bytes(), "huge exponents");
    check(BLOB, &[0xFF; 4096], "0xFF bytes");
    check(SNIPPET, &[0u8; 4096], "NUL bytes");
    check(BLOB, b"\xEF\xBB\xBF{\"a\":\"\xC3\x28\"}", "invalid UTF-8");
}
