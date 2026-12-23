//! Skin seams of the player body (docs/tech/npc-re/skin-seams-diagnostic.md): the vertices that coincide in space, on the middle line of the
//! body and on the joins between the body pieces (`top`, `glv`, `dwn`, `sho`), read from the raw `.mdl` of the game. Needs `XIVSIM_GAME_DIR`
//! (the installed game, read only); returns at once without it. Prints the measures with `--nocapture`.

use std::collections::HashMap;
use std::path::Path;

use xivsim_extract::sqpack::{ReadError, SqPack};
use xivsim_xivformats::mdl::{usage, vertex_type, MdlFile};
use xivsim_xivformats::source::GameSource;
use xivsim_xivformats::FormatError;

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

fn game() -> Option<Arch> {
    let root = xivsim_extract::locate::game_dir(Path::new(&std::env::var("XIVSIM_GAME_DIR").ok()?))?;
    Some(Arch(SqPack::open(&root.join("sqpack"))))
}

#[derive(Clone)]
struct V {
    part: &'static str,
    mesh: usize,
    pos: [f32; 3],
    n: [f32; 3],
    t: [f32; 3],
    w: f32,
    uv: [f32; 2],
    col: [f32; 4],
}

fn norm(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
    [v[0] / l, v[1] / l, v[2] / l]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn load(g: &Arch, race: &str) -> Vec<V> {
    let mut out = Vec::new();
    for part in ["top", "glv", "dwn", "sho"] {
        let path = if race.ends_with('E') {
            format!("chara/equipment/e0000/model/{}e0000_{part}.mdl", &race[..5])
        } else {
            format!("chara/human/{race}/obj/body/b0001/model/{race}b0001_{part}.mdl")
        };
        let mdl = match MdlFile::read(g, &path) {
            Ok(m) => m,
            Err(e) => {
                println!("{race} {part}: {}", e.to_string().len() > 0);
                continue;
            }
        };
        for mi in mdl.lod_meshes(0) {
            let gm = mdl.mesh_geometry(0, mi).unwrap();
            let decl = &mdl.vertex_declarations[mi];
            let el = |u: u8| decl.elements.iter().find(|e| e.usage == u).map(|e| e.ty);
            println!(
                "{race} {part} mesh {mi}: material {} n={} normal ty={:?} tangent1 ty={:?} uv ty={:?} skinned={}",
                gm.material,
                gm.positions.len(),
                el(usage::NORMAL),
                el(usage::TANGENT1),
                el(usage::UV),
                gm.skinned
            );
            if !gm.material.contains("b0001") {
                continue;
            }
            let Some(tan) = &gm.tangents else { continue };
            let unorm = matches!(el(usage::TANGENT1), Some(vertex_type::NBYTE4));
            let name: &'static str = Box::leak(part.to_string().into_boxed_str());
            for i in 0..gm.positions.len() {
                let t = tan[i];
                let (t3, w) = if unorm { ([t[0] * 2.0 - 1.0, t[1] * 2.0 - 1.0, t[2] * 2.0 - 1.0], if t[3] > 0.5 { 1.0 } else { -1.0 }) } else { ([t[0], t[1], t[2]], if t[3] < 0.0 { -1.0 } else { 1.0 }) };
                out.push(V { part: name, mesh: mi, pos: gm.positions[i], n: norm(gm.normals[i]), t: norm(t3), w, uv: [gm.uvs[i][0], gm.uvs[i][1]], col: gm.colors[i] });
            }
        }
    }
    out
}

fn key(p: [f32; 3]) -> (i32, i32, i32) {
    ((p[0] * 2000.0).round() as i32, (p[1] * 2000.0).round() as i32, (p[2] * 2000.0).round() as i32)
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// Is the stored frame (Tangent1, binormal sign) the frame of the UV layout? Per triangle: dP/du and dP/dv from the positions and UV0;
/// per vertex: the angle between the stored T and the layout's dP/du (projected on the tangent plane), and the side of the stored
/// B = w cross(T, N) against dP/dv. Counted per piece.
#[test]
fn the_stored_frame_follows_the_uv_layout() {
    let Some(g) = game() else { return };
    for race in ["c0101", "c0201E"] {
        for part in ["top", "glv", "dwn", "sho"] {
            let path = if race.ends_with('E') { format!("chara/equipment/e0000/model/{}e0000_{part}.mdl", &race[..5]) } else { format!("chara/human/{race}/obj/body/b0001/model/{race}b0001_{part}.mdl") };
            let mdl = MdlFile::read(&g, &path).unwrap();
            for mi in mdl.lod_meshes(0) {
                let gm = mdl.mesh_geometry(0, mi).unwrap();
                if !gm.material.contains("b0001") {
                    continue;
                }
                let tan = gm.tangents.as_ref().unwrap();
                let n = gm.positions.len();
                let mut du = vec![[0f32; 3]; n];
                let mut dv = vec![[0f32; 3]; n];
                for tri in gm.indices.chunks(3) {
                    if tri.len() < 3 {
                        continue;
                    }
                    let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                    let (e1, e2) = (sub3(gm.positions[b], gm.positions[a]), sub3(gm.positions[c], gm.positions[a]));
                    let (u1, v1) = (gm.uvs[b][0] - gm.uvs[a][0], gm.uvs[b][1] - gm.uvs[a][1]);
                    let (u2, v2) = (gm.uvs[c][0] - gm.uvs[a][0], gm.uvs[c][1] - gm.uvs[a][1]);
                    let det = u1 * v2 - u2 * v1;
                    if det.abs() < 1e-12 {
                        continue;
                    }
                    let r = 1.0 / det;
                    let pu = [(e1[0] * v2 - e2[0] * v1) * r, (e1[1] * v2 - e2[1] * v1) * r, (e1[2] * v2 - e2[2] * v1) * r];
                    let pv = [(e2[0] * u1 - e1[0] * u2) * r, (e2[1] * u1 - e1[1] * u2) * r, (e2[2] * u1 - e1[2] * u2) * r];
                    let area = {
                        let c = cross(e1, e2);
                        (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt()
                    };
                    for &i in &[a, b, c] {
                        for k in 0..3 {
                            du[i][k] += norm(pu)[k] * area;
                            dv[i][k] += norm(pv)[k] * area;
                        }
                    }
                }
                // handedness of the layout: sign of (dP/du x dP/dv) . N ; the stored one: w, the sign of (T x B) . N with B = w T x N ... reported both
                let (mut abs_u, mut abs_v, mut pos_v, mut dn_t) = (0f32, 0f32, 0f32, 0f32);
                let (mut cu_sum, mut cu_abs, mut pos_u) = (0f32, 0f32, 0usize);
                let (mut cos_t, mut cnt, mut bad_t, mut agree_b, mut disagree_b, mut by_w) = (0f32, 0usize, 0usize, 0usize, 0usize, [0usize; 2]);
                for i in 0..n {
                    let nn = norm(gm.normals[i]);
                    let t3 = norm([tan[i][0] * 2.0 - 1.0, tan[i][1] * 2.0 - 1.0, tan[i][2] * 2.0 - 1.0]);
                    let w = if tan[i][3] > 0.5 { 1.0 } else { -1.0 };
                    let proj = |v: [f32; 3]| norm(sub3(v, [nn[0] * dot(v, nn), nn[1] * dot(v, nn), nn[2] * dot(v, nn)]));
                    let (pu, pv) = (proj(du[i]), proj(dv[i]));
                    if dot(du[i], du[i]) < 1e-12 {
                        continue;
                    }
                    let c = dot(t3, pu);
                    abs_u += c.abs();
                    abs_v += dot(t3, pv).abs();
                    pos_v += dot(t3, pv);
                    let tl = (t3[0] * t3[0] + t3[1] * t3[1] + t3[2] * t3[2]).sqrt();
                    let _ = tl;
                    dn_t += dot(t3, nn).abs();
                    cos_t += c;
                    cnt += 1;
                    if c < 0.9 {
                        bad_t += 1;
                    }
                    // the game's v4 (skin_vs0.asm o4) = w * cross(T1, N): the layout's +u axis when the frame is right
                    let b_game = cross(t3, nn).map(|x| x * w);
                    let cu = dot(norm(b_game), pu);
                    cu_sum += cu;
                    cu_abs += cu.abs();
                    if cu > 0.0 {
                        pos_u += 1;
                    }
                    if dot(b_game, pv) > 0.0 {
                        agree_b += 1;
                        by_w[(w > 0.0) as usize] += 1;
                    } else {
                        disagree_b += 1;
                    }
                }
                println!("   v4 = w T1 x N against +dP/du: mean cos {:.3}, mean |cos| {:.3}, positive on {pos_u} of {cnt}", cu_sum / cnt.max(1) as f32, cu_abs / cnt.max(1) as f32);
                // the stored Tangent1 is the game's binormal (green axis, -dP/dv) and w T1 x N its tangent (red axis, +dP/du): the shader
                // maps the normal map's x on the second and y on the first (xiv_model.wesl, skin_vs0.asm o4 / o5)
                assert_eq!(pos_u, cnt, "{race} {part}: w T1 x N must lie along +dP/du on every vertex");
                assert!(cu_sum / cnt as f32 > 0.95, "{race} {part}");
                assert!(pos_v / (cnt as f32) < -0.9, "{race} {part}: T1 must lie along -dP/dv");
                assert!(abs_u / (cnt as f32) < 0.1, "{race} {part}: T1 is not the +u axis");
                println!("   mean |cos(T,du)| {:.3} |cos(T,dv)| {:.3} cos(T,dv) {:.3} |T.N| {:.3}", abs_u / cnt.max(1) as f32, abs_v / cnt.max(1) as f32, pos_v / cnt.max(1) as f32, dn_t / cnt.max(1) as f32);
                println!(
                    "{race} {part} mesh {mi}: {cnt} vertices, mean cos(T, dP/du) {:.4}, T off the layout (cos<0.9): {bad_t}; B_game = w T x N along +dP/dv: {agree_b}, against: {disagree_b} (agree by w: w<0 {}, w>0 {})",
                    cos_t / cnt.max(1) as f32,
                    by_w[0],
                    by_w[1]
                );
            }
        }
    }
}

#[test]
fn default_pieces_and_their_materials() {
    let Some(g) = game() else { return };
    for race in ["c0101", "c0201"] {
        for part in ["top", "glv", "dwn", "sho"] {
            let path = format!("chara/equipment/e0000/model/{race}e0000_{part}.mdl");
            let Ok(mdl) = MdlFile::read(&g, &path) else {
                println!("{path}: absent");
                continue;
            };
            println!("{path}: materials {:?} attributes {:?}", mdl.material_names(), mdl.attribute_names());
            for mi in mdl.lod_meshes(0) {
                let gm = mdl.mesh_geometry(0, mi).unwrap();
                println!("   mesh {mi}: {} verts, material {}", gm.positions.len(), gm.material);
            }
        }
    }
}

#[test]
fn coincident_vertices_of_the_body_pieces() {
    let Some(g) = game() else { return };
    for race in ["c0101", "c0201E", "c0801E"] {
        let vs = load(&g, race);
        let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
        for (i, v) in vs.iter().enumerate() {
            grid.entry(key(v.pos)).or_default().push(i);
        }
        // pairs by (part, part) class
        let mut stats: HashMap<String, (usize, usize, usize, usize, f32, f32)> = HashMap::new();
        if vs.is_empty() {
            continue;
        }
        let mut shown = 0;
        let mut mid = (0usize, 0usize, 0usize, 0usize, 0f32);
        for ids in grid.values() {
            for a in 0..ids.len() {
                for b in a + 1..ids.len() {
                    let (x, y) = (&vs[ids[a]], &vs[ids[b]]);
                    let cls = if x.part == y.part && x.mesh == y.mesh { format!("{} same mesh", x.part) } else if x.part == y.part { format!("{} between meshes", x.part) } else { let (p, q) = if x.part < y.part { (x.part, y.part) } else { (y.part, x.part) }; format!("{p}/{q}") };
                    let nd = dot(x.n, y.n);
                    let td = dot(x.t, y.t);
                    if x.part != y.part {
                        let cd = (0..4).map(|k| (x.col[k] - y.col[k]).abs()).fold(0.0, f32::max);
                        if cd > 0.02 && shown < 6 {
                            shown += 1;
                            println!("  colour {}-{} at {:?}: {:?} vs {:?}", x.part, y.part, x.pos, x.col, y.col);
                        }
                    }
                    let e = stats.entry(cls).or_insert((0, 0, 0, 0, 1.0, 0.0));
                    e.0 += 1;
                    if nd < 0.9999 { e.1 += 1; }
                    if td < 0.9999 { e.2 += 1; }
                    if x.w != y.w { e.3 += 1; }
                    e.4 = e.4.min(nd);
                    e.5 = e.5.max(((x.uv[0] - y.uv[0]).powi(2) + (x.uv[1] - y.uv[1]).powi(2)).sqrt());
                }
            }
        }
        println!("== {race}: {} vertices; coincident pairs (n = pairs, dn = normals differing, dt = tangents differing, dw = w sign differing, min n.n, max uv distance)", vs.len());
        let mut keys: Vec<_> = stats.keys().cloned().collect();
        keys.sort();
        for k in keys {
            let e = &stats[&k];
            println!("  {k:<22} n={:<5} dn={:<5} dt={:<5} dw={:<5} min_n.n={:.4} max_uv_d={:.4}", e.0, e.1, e.2, e.3, e.4, e.5);
            // the pieces of the body agree on the normal wherever they meet (the joins are not a normal discontinuity)
            if k.contains('/') {
                assert_eq!(e.1, 0, "{race} {k}: normals of coincident vertices differ");
            }
        }
        // the middle line: vertices with |x| ~ 0, and their mirror partners (x -> -x) at the same y z
        let mut by_yz: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (i, v) in vs.iter().enumerate() {
            if v.pos[0].abs() < 0.0005 {
                by_yz.entry(((v.pos[1] * 2000.0).round() as i32, (v.pos[2] * 2000.0).round() as i32)).or_default().push(i);
            }
        }
        let on_mid: usize = by_yz.values().map(|v| v.len()).sum();
        let mut multi = 0usize;
        for ids in by_yz.values() {
            if ids.len() < 2 { continue; }
            multi += 1;
            for a in 0..ids.len() {
                for b in a + 1..ids.len() {
                    let (x, y) = (&vs[ids[a]], &vs[ids[b]]);
                    mid.0 += 1;
                    if dot(x.n, y.n) < 0.9999 { mid.1 += 1; }
                    if x.w != y.w { mid.2 += 1; }
                    if dot(x.t, y.t) < 0.9999 { mid.3 += 1; }
                    mid.4 = mid.4.min(dot(x.n, y.n));
                }
            }
        }
        println!("  middle line |x|<0.5mm: {on_mid} vertices, {multi} places with several vertices, pairs {} dn={} dw={} dt={} min_n.n={:.4}", mid.0, mid.1, mid.2, mid.3, mid.4);
        // normal x component on the middle line: should be ~0 (mirror symmetric body)
        let mut nx = vec![];
        for ids in by_yz.values() { for &i in ids { nx.push(vs[i].n[0].abs()); } }
        nx.sort_by(|a, b| a.partial_cmp(b).unwrap());
        if !nx.is_empty() { println!("  |n.x| on the middle line: median {:.4} max {:.4}", nx[nx.len() / 2], nx[nx.len() - 1]); }
    }
}
