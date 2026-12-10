//! Size of game models from their header bounding boxes: `mdl_bbox <file.mdl>...` prints, per file, the extent of the model's
//! bounding box (x y z, model units) and its longest side. Used to measure the default weapon of each class for `skinfit`
//! (`tools/skinfit/src/jobs.rs`, `weapon_len`); the files come from `collect raw`.
use xivsim_xivformats::mdl::MdlFile;

fn main() {
    for p in std::env::args().skip(1) {
        let bytes = match std::fs::read(&p) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{p}: {e}");
                continue;
            }
        };
        match MdlFile::parse(&bytes) {
            Ok(m) => {
                let b = &m.model_bounding_boxes;
                let e = [b.max[0] - b.min[0], b.max[1] - b.min[1], b.max[2] - b.min[2]];
                let longest = e.iter().cloned().fold(0.0f32, f32::max);
                println!("{} extent {:.3} {:.3} {:.3} longest {:.3}", p.rsplit(['/', '\\']).next().unwrap_or(&p), e[0], e[1], e[2], longest);
            }
            Err(e) => eprintln!("{p}: {e}"),
        }
    }
}
