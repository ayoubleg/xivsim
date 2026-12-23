//! Prints, for each particle of an AVFX, the fields that decide its particle-type path (type, RBDT, RMT, UvSN, texture
//! slots, Smpl block values, model numbers). Usage: `cargo run -p xivsim-xvfx --example xvfx-info -- <pack game dir> <avfx path>...`

use xivsim_xivformats::avfx::chunk::ChunkList;
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::DirSource;
use xivsim_xvfx::def::raw_int;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: xvfx-info <game dir> <avfx path>...");
        std::process::exit(2);
    }
    let src = DirSource::new(&args[0]);
    for path in &args[1..] {
        let f = match AvfxFile::load(&src, path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("{path}: {e}");
                continue;
            }
        };
        println!("== {path}: {} particles, {} models, {} textures", f.particles.len(), f.models.len(), f.textures.len());
        for (mi, m) in f.models.iter().enumerate() {
            println!("   model {mi}: {} vertices, {} indices, {} emit vertices, {} emit order", m.vertices.len(), m.indices.len(), m.emit_vertices.len(), m.emit_order.len());
        }
        // emitters: billboard / rotation fields and the items (PICd, influence flags) that decide where a particle faces
        let def = xivsim_xvfx::def::EffectDef::new(f.clone());
        for e in &def.emitters {
            println!(
                "e{:<2} EVT {} RBDT {} RoOT {} CCOT {} life {} shape cls {} order {} mdno {}",
                e.index, e.kind, e.billboard, e.rot_order, e.coord_order, e.life, e.shape.cls, e.shape.order, e.shape.mdno
            );
            for it in &e.items {
                println!(
                    "     {} {:<2} CrTm {} CrCn {} GenD {} PICd {} infPos {} infRot {} infScl {} BIA {:?}",
                    if it.is_emitter { "ItEm" } else { "ItPr" },
                    it.target,
                    it.kind,
                    it.cnt,
                    it.gend,
                    it.pic,
                    it.inf_pos,
                    it.inf_rot,
                    it.inf_scale,
                    it.bia
                );
            }
        }
        // `XVFX_INFO_RAW=5` also prints the raw chunk tree of particle 5 (every field the file holds)
        let raw_of: Option<usize> = std::env::var("XVFX_INFO_RAW").ok().and_then(|v| v.parse().ok());
        for p in &f.particles {
            let r = &p.raw;
            if raw_of == Some(p.index) {
                println!("{r:#?}");
            }
            let d = r.child("Data");
            let sm = r.child("Smpl");
            let di = |t: &str| d.and_then(|d| raw_int(d, t));
            let si = |t: &str| sm.and_then(|s| raw_int(s, t));
            let tex: Vec<String> = p.textures.iter().map(|t| format!("{}:{}{}", t.slot, t.texture_index, if t.enabled { "" } else { "(off)" })).collect();
            println!(
                "p{:<2} type {:2} life {:5} RBDT {:2} RMT {:2} UvSN {:?} bSCt {:?} tex [{}] model_list {:?} MNRv {:?} MNRi {:?} bShp {:?} FrsT {:?} WUvT {:?} Smpl {} CCnt {:?} SIPT {:?} SIDT {:?} IJMN {:?} VBMN {:?} SBDT {:?} bLgt {:?} bMV {:?} bLoc {:?} DlAR {:?} EvAR {:?} ShT {:?}",
                p.index,
                p.kind,
                p.life,
                p.billboard,
                p.draw_mode,
                raw_int(r, "UvSN"),
                raw_int(r, "bSCt"),
                tex.join(" "),
                p.model_list,
                di("MNRv"),
                di("MNRi"),
                di("bShp"),
                di("FrsT"),
                di("WUvT"),
                sm.is_some(),
                si("CCnt"),
                si("SIPT"),
                si("SIDT"),
                si("IJMN"),
                si("VBMN"),
                si("SBDT"),
                di("bLgt"),
                di("bMV"),
                di("bLoc"),
                raw_int(r, "DlAR"),
                raw_int(r, "EvAR"),
                raw_int(r, "ShT"),
            );
        }
    }
}
