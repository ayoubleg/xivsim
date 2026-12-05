//! Powder item creation, simulation and quad build, and the Disc grid, against the Godot sim's C++ twin (Waju-Sims
//! `native/xiv_vfx_native/src/create.cpp` + `core.cpp`, bit-identical to the GDScript per its own test suite) on random
//! synthetic inputs (no game data). Data: `tests/data/powder_oracle.txt`, made by `tools/powder_oracle/build.ps1`.
//!
//! Compared bit for bit: the stream state after the creation (items + one jitter draw per item), every creation field
//! of every item, the state and age of every item after each simulated frame (2 passes of 0.1-frame sub-steps), and
//! the built vertices (positions, UVs, colours, indices) of every frame; the Disc positions, colours, UVs and indices.

use xivsim_xvfx::draw::Geometry;
use xivsim_xvfx::kinds::geom::{disc_mesh, DiscS};
use xivsim_xvfx::kinds::powder::{powder_build, powder_items, powder_sim, ItemsS, PModel, SimS, POWDER_SIM_PASSES};
use xivsim_xvfx::math::{Basis, Vec3, Xform};
use xivsim_xvfx::rng::Rng;

struct Tok<'a> {
    it: std::str::SplitWhitespace<'a>,
}

impl<'a> Tok<'a> {
    fn s(&mut self) -> &'a str {
        self.it.next().expect("token")
    }
    fn tag(&mut self, t: &str) {
        assert_eq!(self.s(), t);
    }
    fn i(&mut self) -> i64 {
        self.s().parse().expect("int")
    }
    fn d(&mut self) -> f64 {
        f64::from_bits(u64::from_str_radix(self.s(), 16).expect("hex64"))
    }
    fn f(&mut self) -> f32 {
        f32::from_bits(u32::from_str_radix(self.s(), 16).expect("hex32"))
    }
    fn xf(&mut self) -> Xform {
        self.tag("w");
        let mut r = [[0.0f32; 3]; 3];
        for row in r.iter_mut() {
            for v in row.iter_mut() {
                *v = self.f();
            }
        }
        let o = Vec3::new(self.f(), self.f(), self.f());
        Xform::new(Basis { rows: r }, o)
    }
    fn model(&mut self, name: &str) -> PModel {
        self.tag(name);
        let _active = self.i();
        let ni = self.i();
        let idx = (0..ni).map(|_| self.i()).collect();
        let nv = self.i();
        let v = (0..nv)
            .map(|_| {
                let p = Vec3::new(self.f(), self.f(), self.f());
                let n = Vec3::new(self.f(), self.f(), self.f());
                (p, n)
            })
            .collect();
        PModel { idx, v }
    }
}

fn data() -> Option<String> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/powder_oracle.txt");
    std::fs::read_to_string(p).ok()
}

#[test]
fn powder_and_disc_against_cpp() {
    let Some(text) = data() else {
        eprintln!("skip: tests/data/powder_oracle.txt absent (run tools/powder_oracle/build.ps1)");
        return;
    };
    let (mut cases, mut frames, mut sprites, mut discs) = (0, 0, 0, 0);
    for line in text.lines() {
        let mut t = Tok { it: line.split_whitespace() };
        let kind = t.s();
        let case = t.i();
        if kind == "P" {
            t.tag("prm");
            let p: Vec<f64> = (0..37).map(|_| t.d()).collect();
            let s = ItemsS {
                n: p[0] as i64,
                g: p[1] as i64,
                posmode: p[2] as i64,
                dirmode: p[3] as i64,
                bind_model: p[4] as i64,
                div: p[5] as i64,
                texrand: p[6] as i64,
                indep: p[7] as i64,
                flip: p[8] as i64,
                life_g: p[9] as i64,
                life_r: p[10] as i64,
                trows: p[11] as i64,
                tcols: p[12] as i64,
                f00: p[14],
                f04: p[15],
                f08: p[16],
                f38: p[17],
                f3c: p[18],
                f40: p[19],
                f44: p[20],
                bases: [p[21], p[22], p[23], p[24], p[25], p[26]],
                rngs: [p[27], p[28], p[29], p[30], p[31], p[32]],
                f78: p[33],
                f7c: p[34],
                f80: p[35],
                f84: p[36],
                pos_model: 0,
            };
            let crlr = p[13] as i64;
            t.tag("rng");
            let mut rng = Rng { s: [t.i() as u32, t.i() as u32, t.i() as u32, t.i() as u32] };
            let pm = t.model("pm");
            let bm = t.model("bm");
            let models = vec![pm, bm];
            let mut items = powder_items(&s, &models, &mut rng);
            let jit: Vec<i64> = (0..items.len()).map(|_| (((crlr * 2 + 1) * i64::from(rng.next() & 0xffff)) >> 16) - crlr).collect();
            t.tag("out");
            let want = Rng { s: [t.i() as u32, t.i() as u32, t.i() as u32, t.i() as u32] };
            assert_eq!(rng, want, "case {case}: stream after the creation");
            let n = items.len();
            t.tag("fi");
            for (k, it) in items.iter().enumerate() {
                let fi: Vec<i64> = (0..13).map(|_| t.i()).collect();
                let got = [i64::from(it.state), it.life, it.tex, it.flip, it.b4d, it.b4e, it.roll[0], it.roll[1], it.roll[2], it.roll[3], it.roll[4], it.roll[5], jit[k]];
                assert_eq!(got.to_vec(), fi, "case {case} item {k}: int fields");
            }
            t.tag("fd");
            for (k, it) in items.iter().enumerate() {
                let fd: Vec<f64> = (0..13).map(|_| t.d()).collect();
                let got = [
                    it.age,
                    it.pos_len,
                    it.pos[0] as f64,
                    it.pos[1] as f64,
                    it.pos[2] as f64,
                    it.dir_len,
                    it.dir[0] as f64,
                    it.dir[1] as f64,
                    it.dir[2] as f64,
                    it.bind_len,
                    it.bind[0] as f64,
                    it.bind[1] as f64,
                    it.bind[2] as f64,
                ];
                for (j, (a, b)) in got.iter().zip(fd.iter()).enumerate() {
                    assert_eq!(a.to_bits(), b.to_bits(), "case {case} item {k}: double field {j}: {a} vs {b}");
                }
            }
            t.tag("sim");
            let sim: Vec<f64> = (0..15).map(|_| t.d()).collect();
            t.tag("build");
            let b: Vec<f64> = (0..57).map(|_| t.d()).collect();
            let w = t.xf();
            let f = |x: f64| x as f32;
            let ss = SimS {
                ca: Vec3::new(f(sim[4]), f(sim[5]), f(sim[6])),
                cg: Vec3::new(f(b[0]), f(b[1]), f(b[2])),
                ird0: sim[9],
                ird1: sim[10],
                llin: 0.0,
                llax: 0.0,
                cril: sim[11] as i64,
                crlr,
                bcrn: sim[12] != 0.0,
                bbnp: b[10] != 0.0,
                bsnp: b[3] != 0.0,
                sipt: s.posmode,
                vbmn: s.bind_model,
                t: [b[21], b[22], b[23], b[24]],
                c: [0, 1, 2, 3].map(|k| [f(b[25 + k * 4]), f(b[26 + k * 4]), f(b[27 + k * 4]), f(b[28 + k * 4])]),
                pvt: [f(b[19]), f(b[20])],
                sb: [f(b[15]), f(b[16])],
                se: [f(b[17]), f(b[18])],
                sc: b[14],
                ucu: b[4] as i64,
                ucv: b[5] as i64,
                uiv: sim[14] as i64,
                uvlc: sim[13] as i64,
            };
            assert_eq!(sim[2] != 0.0, ss.bbnp || ss.sipt == 2, "case {case}: local flag");
            let rows = [Vec3::new(f(b[41]), f(b[42]), f(b[43])), Vec3::new(f(b[44]), f(b[45]), f(b[46])), Vec3::new(f(b[47]), f(b[48]), f(b[49]))];
            let eff = Vec3::new(f(b[50]), f(b[51]), f(b[52]));
            t.tag("frames");
            let nf = t.i();
            for fr in 0..nf {
                for _ in 0..POWDER_SIM_PASSES {
                    powder_sim(&mut items, &ss, &jit, &w, sim[0]);
                }
                t.tag("st");
                for (k, it) in items.iter().enumerate() {
                    assert_eq!(i64::from(it.state), t.i(), "case {case} frame {fr} item {k}: state");
                }
                t.tag("age");
                for (k, it) in items.iter().enumerate() {
                    let a = t.d();
                    if it.state != 2 {
                        // the C++ twin skips dead items (their age is read by nobody); the GDScript reference adds 0.1
                        assert_eq!(it.age.to_bits(), a.to_bits(), "case {case} frame {fr} item {k}: age");
                    }
                }
                t.tag("na");
                let na = t.i() as usize;
                let pos: Vec<f32> = (0..na * 12).map(|_| t.f()).collect();
                let uv: Vec<f32> = (0..na * 8).map(|_| t.f()).collect();
                let col: Vec<f32> = (0..na * 16).map(|_| t.f()).collect();
                let idx: Vec<i64> = (0..na * 6).map(|_| t.i()).collect();
                match powder_build(&items, &ss, &jit, &w, eff, rows) {
                    Geometry::Default => assert_eq!(na, 0, "case {case} frame {fr}: nothing built"),
                    Geometry::Mesh { pos: gp, uv: gu, col: gc, idx: gi } => {
                        let flat3: Vec<f32> = gp.iter().flatten().copied().collect();
                        let flat2: Vec<f32> = gu.iter().flatten().copied().collect();
                        let flat4: Vec<f32> = gc.iter().flatten().copied().collect();
                        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
                        assert_eq!(bits(&flat3), bits(&pos), "case {case} frame {fr}: positions");
                        assert_eq!(bits(&flat2), bits(&uv), "case {case} frame {fr}: uvs");
                        assert_eq!(bits(&flat4), bits(&col), "case {case} frame {fr}: colours");
                        assert_eq!(gi.iter().map(|i| i64::from(*i)).collect::<Vec<_>>(), idx, "case {case} frame {fr}: indices");
                        sprites += na;
                    }
                    g => panic!("unexpected geometry {g:?}"),
                }
                frames += 1;
            }
            let _ = n;
            cases += 1;
        } else if kind == "D" {
            t.tag("prm");
            let p: Vec<f64> = (0..22).map(|_| t.d()).collect();
            let m = t.xf();
            let s = DiscS {
                r0: p[0],
                r1: p[1],
                w0: p[2],
                w1: p[3],
                hin0: p[4],
                hin1: p[5],
                hout0: p[6],
                hout1: p[7],
                ang: p[8],
                pifu: p[9],
                ss: p[10],
                rows: p[11] as i64,
                cols: p[12] as i64,
                parts: p[13] as i64,
            };
            let cei = [p[14], p[15], p[16], p[17]];
            let ceo = [p[18], p[19], p[20], p[21]];
            t.tag("nv");
            let nv = t.i() as usize;
            let ni = t.i() as usize;
            let pos: Vec<f32> = (0..nv * 3).map(|_| t.f()).collect();
            let col: Vec<f32> = (0..nv * 4).map(|_| t.f()).collect();
            let uvt: Vec<f32> = (0..nv * 2).map(|_| t.f()).collect();
            let idx: Vec<i64> = (0..ni).map(|_| t.i()).collect();
            let Geometry::Mesh { pos: gp, uv: gu, col: gc, idx: gi } = disc_mesh(&m, &s, cei, ceo) else { panic!("disc mesh") };
            let bits = |v: Vec<f32>| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(gp.iter().flatten().copied().collect()), bits(pos), "disc {case}: positions");
            assert_eq!(bits(gc.iter().flatten().copied().collect()), bits(col), "disc {case}: colours");
            assert_eq!(bits(gu.iter().flatten().copied().collect()), bits(uvt), "disc {case}: uv");
            assert_eq!(gi.iter().map(|i| i64::from(*i)).collect::<Vec<_>>(), idx, "disc {case}: indices");
            discs += 1;
        }
    }
    eprintln!("{cases} powder cases, {frames} frames, {sprites} sprites built, {discs} discs: bit-identical to the C++ twin");
    assert!(cases > 0 && discs > 0);
}
