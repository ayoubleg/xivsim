//! Test-only port of `Waju-Sims/tools/XivExport/Vfx/AvfxJson.cs` (`Build`, `RawFill`, `CurvesUnder`, `ClipsOf`,
//! `VelRot`): builds the `.xvfx.json` tree from our parse so it can be compared field by field with the file the C#
//! exporter wrote. Not part of the library (the runtime reads the AVFX itself; the JSON is the Godot transport format).

use serde_json::{json, Map, Value};
use xivsim_xivformats::avfx::chunk::{Chunk, ChunkList};
use xivsim_xivformats::avfx::{enums, AvfxFile, Curve, Curve3, CurveColor, EmitItem};
use xivsim_xivformats::bytes::{f32_at, hex_upper, i16_at, i32_at};

fn f(x: f32) -> Value {
    serde_json::Number::from_f64(x as f64).map(Value::Number).unwrap_or_else(|| Value::String(format!("{x}")))
}

fn curve(c: &Option<Curve>) -> Value {
    match c {
        None => Value::Null,
        Some(c) => json!({
            "pre": c.pre, "post": c.post, "random": c.random,
            "keys": c.keys.iter().map(|k| json!([k.time, k.kind, f(k.data[0]), f(k.data[1]), f(k.data[2])])).collect::<Vec<_>>(),
        }),
    }
}

fn curve3(c: &Option<Curve3>) -> Value {
    match c {
        None => Value::Null,
        Some(c) => json!({
            "axis_connect": c.axis_connect, "axis_connect_random": c.axis_connect_random,
            "x": curve(&c.x), "y": curve(&c.y), "z": curve(&c.z), "rx": curve(&c.rx), "ry": curve(&c.ry), "rz": curve(&c.rz),
        }),
    }
}

fn color(c: &Option<CurveColor>) -> Value {
    match c {
        None => Value::Null,
        Some(c) => json!({
            "rgb": curve(&c.rgb), "a": curve(&c.a), "bri": curve(&c.bri),
            "scl_r": curve(&c.scl_r), "scl_g": curve(&c.scl_g), "scl_b": curve(&c.scl_b), "scl_a": curve(&c.scl_a),
        }),
    }
}

const RAW_SKIP: [&str; 17] = [
    "Keys", "ItPr", "ItEm", "Item", "Trgr", "Tex", "Modl", "Schd", "TmLn", "Emit", "Ptcl", "Efct", "Bind", "VDrw",
    "VIdx", "VEmt", "VNum",
];

/// AvfxJson.cs `RawFill` over a list of chunks.
fn raw_fill(kids: &[Chunk], o: &mut Map<String, Value>, of: &mut Map<String, Value>) {
    for k in kids {
        let tag = k.name();
        if RAW_SKIP.contains(&tag.as_str()) || o.contains_key(&tag) {
            continue;
        }
        if k.is_leaf() {
            let r = k.raw();
            if (tag == "MdNo" || tag == "MNO") && !r.is_empty() {
                o.insert(format!("{tag}List"), json!(r.iter().map(|b| *b as i8 as i32).collect::<Vec<_>>()));
            }
            if r.len() == 4 {
                o.insert(tag.clone(), json!(i32_at(r, 0).unwrap()));
                let fv = f32_at(r, 0).unwrap();
                if fv.is_normal() {
                    of.insert(tag, f(fv));
                }
            } else if r.len() == 1 {
                o.insert(tag, json!(r[0] as i32));
            } else if r.len() == 2 {
                o.insert(tag, json!(i16_at(r, 0).unwrap() as i32));
            } else {
                o.insert(tag, json!(hex_upper(r)));
            }
        } else if k.child("Keys").is_some() {
            o.insert(tag.clone(), curve(&Curve::from(Some(kids), &tag)));
        } else {
            let mut so = Map::new();
            let mut sf = Map::new();
            raw_fill(k.kids(), &mut so, &mut sf);
            o.insert(tag.clone(), Value::Object(so));
            if !sf.is_empty() {
                of.insert(tag, Value::Object(sf));
            }
        }
    }
}

fn add_raw(target: &mut Map<String, Value>, kids: &[Chunk]) {
    let mut o = Map::new();
    let mut of = Map::new();
    raw_fill(kids, &mut o, &mut of);
    target.insert("raw".into(), Value::Object(o));
    target.insert("raw_f".into(), Value::Object(of));
}

fn raw_items<'a>(items: impl Iterator<Item = &'a [Chunk]>) -> Value {
    Value::Array(
        items
            .map(|c| {
                let mut t = Map::new();
                add_raw(&mut t, c);
                Value::Object(t)
            })
            .collect(),
    )
}

/// AvfxJson.cs `CurvesUnder`.
fn curves_under(c: &Chunk) -> Value {
    fn walk(n: &Chunk, path: &str, o: &mut Map<String, Value>) {
        if n.is_leaf() {
            return;
        }
        for k in n.kids() {
            if k.is("Keys") {
                continue;
            }
            let p = if path.is_empty() { k.name() } else { format!("{path}/{}", k.name()) };
            if k.child("Keys").is_some() {
                if !o.contains_key(&p) {
                    o.insert(p, curve(&Curve::from(Some(n), &k.name())));
                }
            } else {
                walk(k, &p, o);
            }
        }
    }
    let mut o = Map::new();
    walk(c, "", &mut o);
    Value::Object(o)
}

fn data_object(d: &std::collections::BTreeMap<String, f32>) -> Value {
    Value::Object(d.iter().filter(|(_, v)| v.is_finite()).map(|(k, v)| (k.clone(), f(*v))).collect())
}

fn int_object(d: &std::collections::BTreeMap<String, i32>) -> Value {
    Value::Object(d.iter().map(|(k, v)| (k.clone(), json!(v))).collect())
}

fn curve_object(d: &std::collections::BTreeMap<String, Curve>) -> Value {
    Value::Object(d.iter().map(|(k, v)| (k.clone(), curve(&Some(v.clone())))).collect())
}

fn floats(v: impl IntoIterator<Item = f32>) -> Value {
    Value::Array(v.into_iter().map(f).collect())
}

fn emit_item(it: &EmitItem, target_key: &str) -> Value {
    let mut v = json!({
        "count": it.create_count, "start": it.create_time, "gen_delay": it.gen_delay,
        "pic": it.influence_mode, "local_dir": it.local_dir, "enabled": it.enabled, "probability": it.create_prob,
        "inf_scale": it.influence_scale, "inf_rot": it.influence_rotation, "inf_pos": it.influence_position,
        "bia": [f(it.base_angle[0]), f(it.base_angle[1]), f(it.base_angle[2])],
    });
    v.as_object_mut().unwrap().insert(target_key.to_string(), json!(it.target));
    v
}

fn placeholder(kind: i32) -> &'static str {
    match kind {
        0 => "none",
        1 | 8 => "gpu_quad",
        2 => "quad",
        3 | 6 => "ribbon",
        4 => "cylinder",
        5 | 13 => "mesh",
        9 => "disc",
        10 => "decal_plane",
        11 | 12 => "ring",
        14 | 15 => "mesh",
        _ => "quad",
    }
}

/// AvfxJson.cs `Build`. `texture_paths` replaces the exporter's PNG names (see the caller).
pub fn build(file: &AvfxFile, source: &str, texture_paths: Vec<String>) -> Value {
    let root = file.root();
    let mut out = Map::new();
    out.insert("version".into(), json!(1));
    out.insert("source".into(), json!(source));
    out.insert("fps".into(), json!(30));
    let mut header = Map::new();
    let mut header_f = Map::new();
    for leaf in root.kids() {
        if leaf.is_leaf() && leaf.len == 4 {
            header.insert(leaf.name(), json!(i32_at(leaf.raw(), 0).unwrap()));
            let fv = f32_at(leaf.raw(), 0).unwrap();
            if fv.is_finite() {
                header_f.insert(leaf.name(), f(fv));
            }
        }
    }
    out.insert("header".into(), Value::Object(header));
    out.insert("header_f".into(), Value::Object(header_f));
    add_raw(&mut out, root.kids());
    out.insert("textures".into(), json!(texture_paths));

    out.insert(
        "models".into(),
        Value::Array(
            file.models
                .iter()
                .map(|m| {
                    json!({
                        "pos": floats(m.vertices.iter().flat_map(|v| [v.position[0], v.position[1], v.position[2]])),
                        "normal": floats(m.vertices.iter().flat_map(|v| v.normal())),
                        "uv1": floats(m.vertices.iter().flat_map(|v| v.uv[0])),
                        "uv2": floats(m.vertices.iter().flat_map(|v| v.uv[1])),
                        "color": floats(m.vertices.iter().flat_map(|v| v.color_f32())),
                        "idx": m.indices.iter().map(|i| *i as i16 as i32).collect::<Vec<_>>(),
                        "emit_pos": floats(m.emit_vertices.iter().flat_map(|v| v.position)),
                        "emit_normal": floats(m.emit_vertices.iter().flat_map(|v| v.normal)),
                        "emit_order": m.emit_order.iter().map(|i| *i as i32).collect::<Vec<_>>(),
                    })
                })
                .collect(),
        ),
    );

    let sitem = |i: &xivsim_xivformats::avfx::SchedulerItem| json!({"timeline": i.timeline, "start": i.start, "enabled": i.enabled});
    out.insert(
        "schedulers".into(),
        Value::Array(
            file.schedulers
                .iter()
                .map(|s| json!({"items": s.items.iter().map(sitem).collect::<Vec<_>>(), "triggers": s.triggers.iter().map(sitem).collect::<Vec<_>>()}))
                .collect(),
        ),
    );

    out.insert(
        "timelines".into(),
        Value::Array(
            file.timelines
                .iter()
                .map(|t| {
                    let items: Vec<Value> = t
                        .items
                        .iter()
                        .map(|it| {
                            json!({"emitter": it.emitter, "effector": it.effector, "binder": it.binder, "clip": it.clip,
                                   "start": it.start, "end": it.end, "enabled": it.enabled, "platform": it.platform})
                        })
                        .collect();
                    let life = t.items.iter().map(|i| i.end).filter(|e| *e >= 0).max().unwrap_or(0);
                    let mut o = Map::new();
                    o.insert("life".into(), json!(life));
                    o.insert("loop_start".into(), json!(t.loop_start));
                    o.insert("loop_end".into(), json!(t.loop_end));
                    o.insert("binder".into(), json!(t.binder_index));
                    o.insert("items".into(), Value::Array(items));
                    add_raw(&mut o, t.raw.kids());
                    o.insert("raw_items".into(), raw_items(t.items.iter().map(|i| i.raw.as_slice())));
                    o.insert(
                        "clips".into(),
                        Value::Array(
                            t.clips
                                .iter()
                                .map(|c| {
                                    json!({"tag": c.tag, "ints": c.ints,
                                           "floats": c.floats().into_iter().map(|x| f(if x.is_finite() { x } else { 0.0 })).collect::<Vec<_>>(),
                                           "raw": hex_upper(c.raw.raw())})
                                })
                                .collect(),
                        ),
                    );
                    Value::Object(o)
                })
                .collect(),
        ),
    );

    out.insert(
        "emitters".into(),
        Value::Array(
            file.emitters
                .iter()
                .map(|e| {
                    let mut o = json!({
                        "type": e.kind, "type_name": enums::name(enums::EMITTER_TYPE, e.kind),
                        "billboard": e.rot_base, "coord_order": e.coord_order, "rot_order": e.rot_order,
                        "life": f(e.life), "loop_start": e.loop_start, "loop_end": e.loop_end,
                        "child_limit": e.child_limit, "effector": e.effector_index,
                        "create_count": curve(&e.create_count), "create_interval": curve(&e.create_interval),
                        "gravity": curve(&e.gravity), "air": curve(&e.air_resistance),
                        "pos": curve3(&e.position), "rot": curve3(&e.rotation), "scale": curve3(&e.scale),
                        "color": color(&e.color),
                        "shape": data_object(&e.data), "shape_int": int_object(&e.data_int),
                        "shape_curves": curve_object(&e.data_curves),
                        "particles": e.particles.iter().map(|i| emit_item(i, "particle")).collect::<Vec<_>>(),
                        "emitters": e.emitters.iter().map(|i| emit_item(i, "emitter")).collect::<Vec<_>>(),
                    });
                    let o = o.as_object_mut().unwrap();
                    add_raw(o, e.raw.kids());
                    let mut vr = Map::new();
                    for t in ["VRX", "VRXR", "VRY", "VRYR", "VRZ", "VRZR"] {
                        vr.insert(t.into(), curve(&e.vel_rot.get(t).cloned()));
                    }
                    o.insert("vel_rot".into(), Value::Object(vr));
                    o.insert("raw_particles".into(), raw_items(e.particles.iter().map(|i| i.raw.as_slice())));
                    o.insert("raw_emitters".into(), raw_items(e.emitters.iter().map(|i| i.raw.as_slice())));
                    Value::Object(o.clone())
                })
                .collect(),
        ),
    );

    out.insert(
        "particles".into(),
        Value::Array(
            file.particles
                .iter()
                .map(|p| {
                    let tex: Vec<Value> = p
                        .textures
                        .iter()
                        .map(|t| {
                            json!({"slot": t.slot, "enabled": t.enabled, "index": t.texture_index, "txno": t.txno,
                                   "mask": t.mask, "uv_set": t.uv_set, "c2a": t.color_to_alpha, "calc_color": t.calc_color,
                                   "calc_alpha": t.calc_alpha, "border_u": t.border_u, "border_v": t.border_v})
                        })
                        .collect();
                    let uv: Vec<Value> = p
                        .uv_sets
                        .iter()
                        .map(|u| json!({"scale": curve3(&u.scale), "scroll": curve3(&u.scroll), "rot": curve(&u.rot)}))
                        .collect();
                    let mut o = json!({
                        "type": p.kind, "type_name": enums::name(enums::PARTICLE_TYPE, p.kind),
                        "draw": p.draw_mode, "draw_name": enums::name(enums::DRAW_MODE, p.draw_mode),
                        "billboard": p.billboard, "billboard_name": enums::name(enums::ROTATION_DIRECTION_BASE, p.billboard),
                        "coord_order": p.coord_order, "rot_order": p.rot_order, "life": f(p.life),
                        "loop_start": p.loop_start, "loop_end": p.loop_end, "culling": p.culling,
                        "draw_priority": p.draw_priority, "depth_offset": f(p.depth_offset), "depth_test": p.depth_test,
                        "depth_write": p.depth_write, "depth_sort": p.depth_sort,
                        "air": curve(&p.air), "scale": curve3(&p.scale), "rot": curve3(&p.rotation), "pos": curve3(&p.position),
                        "color": color(&p.color), "fres_colb": color(&p.fres_color_b), "fres_cole": color(&p.fres_color_e),
                        "disc_cei": color(&p.disc_edge_in), "disc_ceo": color(&p.disc_edge_out),
                        "tex": tex, "uv_sets": uv, "model": p.model_index,
                        "data": data_object(&p.data), "data_curves": curve_object(&p.data_curves),
                        "simple": p.simple_enable,
                        "smpl_cols": p.simple_cols.iter().map(|v| *v as i32).collect::<Vec<_>>(),
                        "smpl_frames": p.simple_frames.iter().map(|v| *v as i32).collect::<Vec<_>>(),
                        "smpl": data_object(&p.smpl), "smpl_int": int_object(&p.smpl_int),
                        "placeholder": placeholder(p.kind),
                    });
                    let o = o.as_object_mut().unwrap();
                    add_raw(o, p.raw.kids());
                    o.insert("smpl_present".into(), json!(p.raw.child("Smpl").is_some()));
                    Value::Object(o.clone())
                })
                .collect(),
        ),
    );

    out.insert(
        "effectors".into(),
        Value::Array(
            file.effectors
                .iter()
                .map(|e| {
                    let mut o = json!({
                        "type": e.kind, "type_name": enums::name(enums::EFFECTOR_TYPE, e.kind),
                        "loop_start": e.loop_start, "loop_end": e.loop_end, "color": color(&e.color),
                        "data": data_object(&e.data), "placeholder": if e.kind == 0 { "omni" } else { "skip" },
                    });
                    add_raw(o.as_object_mut().unwrap(), e.raw.kids());
                    o
                })
                .collect(),
        ),
    );

    out.insert(
        "binders".into(),
        Value::Array(
            file.binders
                .iter()
                .map(|b| {
                    let mut o = json!({
                        "type": b.kind, "type_name": enums::name(enums::BINDER_TYPE, b.kind),
                        "bind_point": b.bind_point, "bind_point_name": enums::name(enums::BIND_POINT, b.bind_point),
                        "target_point": b.bind_target_point, "bind_id": b.bind_id, "life": b.life, "gen_delay": b.gen_delay,
                        "bfto": b.b_fto, "btsc": b.b_tsc, "bvsc": b.b_vsc, "bvsd": b.b_vsd, "bvsi": b.b_vsi,
                        "btsd": b.b_tsd, "btsi": b.b_tsi, "bstg": b.b_stg, "bvsb": f(b.b_vsb), "rotp": b.rot_type,
                        "data": data_object(&b.data),
                    });
                    let m = o.as_object_mut().unwrap();
                    add_raw(m, b.raw.kids());
                    m.insert("curves".into(), curves_under(&b.raw));
                    o
                })
                .collect(),
        ),
    );
    Value::Object(out)
}
