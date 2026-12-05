//! Curve evaluators against the Godot sim's C++ twin (`native/xiv_vfx_native/src/curve.cpp`, bit-identical to the
//! GDScript `xiv_vfx_engine.gd` per Waju-Sims tests/xvfx_native_test.gd section 8a).
//!
//! Fixture `tests/data/curve_oracle.txt` is produced by `tools/curve_oracle/build.ps1` (synthetic random curves, fixed
//! seed, no game data). Curve evaluation is pure double arithmetic (no sin / cos / pow), so the expected tolerance is
//! ZERO: every value and every RNG state must match bit for bit (NaN matches NaN).

use std::path::Path;
use xivsim_xvfx::curve::{ColorDef, Curve3Def, KeyCurve, RgbCurve};
use xivsim_xvfx::rng::Rng;

struct Rd<'a> {
    v: &'a [f64],
    i: usize,
}

impl Rd<'_> {
    fn d(&mut self) -> f64 {
        let x = self.v[self.i];
        self.i += 1;
        x
    }
    fn n(&mut self) -> i64 {
        self.d() as i64
    }
    /// K record [n, pre, post, n x (T, M, A, B, V)]
    fn key(&mut self, mode: i32) -> KeyCurve {
        let n = self.n();
        let mut k = KeyCurve { pre: self.n(), post: self.n(), mode, ..KeyCurve::default() };
        for _ in 0..n.max(0) {
            k.t.push(self.n());
            k.m.push(self.n());
            k.a.push(self.n());
            k.b.push(self.n());
            k.v.push(self.d());
        }
        k
    }
    /// (present, mode, roll, K) -> (curve, roll)
    fn rand(&mut self) -> (KeyCurve, i32) {
        let _present = self.d();
        let mode = self.n() as i32;
        let roll = self.n() as i32;
        (self.key(mode), roll)
    }
    fn flagged(&mut self) -> KeyCurve {
        let _p = self.d();
        self.key(0)
    }
    fn rgb(&mut self) -> RgbCurve {
        let n = self.n();
        let mut c = RgbCurve { pre: self.n(), post: self.n(), ..RgbCurve::default() };
        for _ in 0..n.max(0) {
            c.t.push(self.d());
            c.m.push(self.n());
            c.v.push([self.d(), self.d(), self.d()]);
        }
        c
    }
}

fn hex64(s: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(s, 16).unwrap())
}

fn hex32(s: &str) -> u32 {
    u32::from_str_radix(s, 16).unwrap()
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

#[test]
fn curves_match_the_cpp_twin() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/curve_oracle.txt");
    let Ok(text) = std::fs::read_to_string(&path) else {
        eprintln!("skip: {} absent (run tools/curve_oracle/build.ps1)", path.display());
        return;
    };
    let (mut nk, mut ng, mut nc, mut nr) = (0, 0, 0, 0);
    let mut bad = Vec::new();
    for (ln, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let tag = &line[..1];
        if tag == "R" {
            let mut r = Rng::new();
            for tok in line[1..].split_whitespace() {
                assert_eq!(r.next(), hex32(tok), "rng stream step {nr}");
                nr += 1;
            }
            continue;
        }
        let (head, rest) = line[2..].split_once(" | ").unwrap();
        let (prog, want) = rest.split_once(" => ").unwrap();
        let head: Vec<&str> = head.split_whitespace().collect();
        let prog: Vec<f64> = prog.split_whitespace().map(hex64).collect();
        let want: Vec<&str> = want.split_whitespace().collect();
        let mut rd = Rd { v: &prog, i: 0 };
        let (a2, a3) = (hex64(head[0]), hex64(head[1]));
        match tag {
            "K" => {
                let dflt = hex64(head[2]);
                let k = rd.key(0);
                let got = k.eval(a2, a3, dflt);
                if !same(got, hex64(want[0])) {
                    bad.push(format!("line {} K: got {got:e} want {:e}", ln + 1, hex64(want[0])));
                }
                nk += 1;
            }
            "G" => {
                let mut rng = Rng { s: [hex32(head[2]), hex32(head[3]), hex32(head[4]), hex32(head[5])] };
                let dflt = rd.d();
                let lay = rd.n();
                let rlay = rd.n();
                let k = [rd.key(0), rd.key(0), rd.key(0)];
                let (rx, ox) = rd.rand();
                let (ry, oy) = rd.rand();
                let (rz, oz) = rd.rand();
                let g = Curve3Def { present: true, axis_connect: lay, axis_connect_random: rlay, k, r: [rx, ry, rz] };
                let got = g.eval(a2, a3, dflt, [ox, oy, oz], &mut rng);
                let ws = [hex32(want[3]), hex32(want[4]), hex32(want[5]), hex32(want[6])];
                for a in 0..3 {
                    if !same(got[a], hex64(want[a])) {
                        bad.push(format!("line {} G axis {a}: got {:e} want {:e}", ln + 1, got[a], hex64(want[a])));
                    }
                }
                if rng.s != ws {
                    bad.push(format!("line {} G rng state differs", ln + 1));
                }
                ng += 1;
            }
            "C" => {
                let mut rng = Rng { s: [hex32(head[2]), hex32(head[3]), hex32(head[4]), hex32(head[5])] };
                let is_dict = rd.d() != 0.0;
                let _rgb_p = rd.d();
                let rgb = rd.rgb();
                let a = rd.flagged();
                let mut ran: [KeyCurve; 4] = Default::default();
                let mut rolls = [0i32; 5];
                for i in 0..4 {
                    let (c, r) = rd.rand();
                    ran[i] = c;
                    rolls[i] = r;
                }
                let mut scl: [KeyCurve; 4] = Default::default();
                for s in scl.iter_mut() {
                    *s = rd.flagged();
                }
                let bri = rd.flagged();
                let (rbri, rr) = rd.rand();
                rolls[4] = rr;
                let c = ColorDef { present: is_dict, rgb, a, ran, scl, bri, rbri };
                let got = c.eval(a2, a3, rolls, &mut rng);
                for i in 0..4 {
                    if !same(got[i], hex64(want[i])) {
                        bad.push(format!("line {} C ch {i}: got {:e} want {:e}", ln + 1, got[i], hex64(want[i])));
                    }
                }
                let ws = [hex32(want[4]), hex32(want[5]), hex32(want[6]), hex32(want[7])];
                if rng.s != ws {
                    bad.push(format!("line {} C rng state differs", ln + 1));
                }
                nc += 1;
            }
            _ => panic!("unknown case {tag}"),
        }
    }
    eprintln!("curve oracle: {nr} rng steps, {nk} key, {ng} 3-axis, {nc} colour cases; {} mismatches", bad.len());
    for b in bad.iter().take(20) {
        eprintln!("  {b}");
    }
    assert!(nk > 0 && ng > 0 && nc > 0);
    assert!(bad.is_empty(), "{} mismatches", bad.len());
}
