//! The `shp_*` shape keys of the human face models: `face_shapes [race-code ...]` (needs `XIVSIM_GAME_DIR`; race codes like `0101`).
//! For every face of the race (`f0001..f0010`, `f0101..f0110`) it prints the shape names, then for one face each shape's LOD 0 tables:
//! shape meshes, values, the range of the base indices against the mesh's index range, the range of the replacing vertices against the
//! mesh's vertex count, and the centre and largest displacement of the vertices that move (model units).
use xivsim_xivformats::mdl::{usage, MdlFile};

fn main() {
    let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else {
        eprintln!("XIVSIM_GAME_DIR is not set");
        return;
    };
    let g = xivsim_extract::Game::open(Some(std::path::Path::new(&game))).expect("game");
    let codes: Vec<String> = std::env::args().skip(1).collect();
    for code in &codes {
        let mut detail_done = false;
        let mut last: Option<String> = None;
        for f in (1..=10).chain(101..=110) {
            let path = format!("chara/human/c{code}/obj/face/f{f:04}/model/c{code}f{f:04}_fac.mdl");
            let Ok(bytes) = g.sqpack.read(&path) else { continue };
            let Ok(m) = MdlFile::parse(&bytes) else { continue };
            let names: Vec<&str> = m.shapes.iter().map(|s| s.name.as_str()).collect();
            let joined = names.join(" ");
            if last.as_deref() == Some(joined.as_str()) {
                println!("c{code} f{f:04}: same shape names");
            } else {
                println!("c{code} f{f:04}: {} shapes, {} meshes(lod0): {joined}", m.shapes.len(), m.lod_meshes(0).len());
                last = Some(joined);
            }
            if detail_done {
                continue;
            }
            detail_done = true;
            let filter = std::env::var("SHAPE_FILTER").unwrap_or_default();
            for s in m.shapes.iter().filter(|s| s.name.contains(&filter)) {
                let (st, n) = (s.shape_mesh_start_index[0] as usize, s.shape_mesh_count[0] as usize);
                let mut line = format!("  {} lod0 shape meshes {n} (start {st}); lod1 {} lod2 {}", s.name, s.shape_mesh_count[1], s.shape_mesh_count[2]);
                for sm in &m.shape_meshes[st..st + n] {
                    let mesh_i = m.meshes.iter().position(|me| me.start_index == sm.mesh_index_offset);
                    let vals = &m.shape_values[sm.shape_value_offset as usize..(sm.shape_value_offset + sm.shape_value_count) as usize];
                    let (bmin, bmax) = vals.iter().fold((u16::MAX, 0u16), |a, v| (a.0.min(v.base_indices_index), a.1.max(v.base_indices_index)));
                    let (rmin, rmax) = vals.iter().fold((u16::MAX, 0u16), |a, v| (a.0.min(v.replacing_vertex_index), a.1.max(v.replacing_vertex_index)));
                    line += &format!("\n    mesh@{} idx {:?} values {} base [{bmin},{bmax}] repl [{rmin},{rmax}]", sm.mesh_index_offset, mesh_i, vals.len());
                    if let Some(mi) = mesh_i {
                        let me = &m.meshes[mi];
                        line += &format!(" (mesh: start {} idx_count {} verts {})", me.start_index, me.index_count, me.vertex_count);
                        if let (Ok(attrs), Ok(ix)) = (m.mesh_attributes(0, mi), m.mesh_indices(0, mi)) {
                            if let Some(p) = attrs.iter().find(|a| a.element.usage == usage::POSITION) {
                                let (mut lo, mut hi, mut far, mut cnt) = ([f32::MAX; 3], [f32::MIN; 3], 0f32, 0);
                                for v in vals {
                                    // the base index is the position in the mesh's own index list, the replacing vertex one of its own vertices
                                    let rel = v.base_indices_index as i64;
                                    if rel as usize >= ix.len() || v.replacing_vertex_index as usize >= p.data.len() {
                                        continue;
                                    }
                                    let old = p.data[ix[rel as usize] as usize];
                                    let new = p.data[v.replacing_vertex_index as usize];
                                    let d = ((new[0] - old[0]).powi(2) + (new[1] - old[1]).powi(2) + (new[2] - old[2]).powi(2)).sqrt();
                                    far = far.max(d);
                                    cnt += 1;
                                    for k in 0..3 {
                                        lo[k] = lo[k].min(old[k]);
                                        hi[k] = hi[k].max(old[k]);
                                    }
                                }
                                line += &format!(" resolved {cnt}/{} from {:.3?}..{:.3?} max move {far:.4}", vals.len(), lo, hi);
                            }
                        }
                    }
                }
                println!("{line}");
            }
        }
    }
}
