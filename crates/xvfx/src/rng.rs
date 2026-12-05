//! The game's ONE global xorshift128 stream and the draw helpers built on it.
//!
//! Port of `xiv_vfx_engine.gd` (Waju-Sims, `scenes/tea/visuals/xiv_vfx/`) lines 785-828 and of its C++ twin
//! `native/xiv_vfx_native/src/curve.hpp` (`struct Rng`). Unit `REF/apricot_port/math/1403b4720_rng_seed.md`
//! (singleton ctor 1403b4720, reset 1403b6110): every random draw of every effect advances this single state, so the
//! ORDER of draws across effects, emitters and particles is part of the behaviour. The runtime owns one [`Rng`] and
//! passes it down; nothing in this crate creates a second stream.

/// Seed written by the singleton ctor (`_rs` initial value, engine.gd:787).
pub const SEED: [u32; 4] = [0x075b_cd15, 0x159a_55e5, 0x1f12_3bb5, 0x0549_1333];

/// The global xorshift128 state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rng {
    pub s: [u32; 4],
}

impl Default for Rng {
    fn default() -> Self {
        Rng { s: SEED }
    }
}

impl Rng {
    pub fn new() -> Rng {
        Rng::default()
    }

    /// Back to the ctor seed (method 1403b6110). The game never calls it after the ctor; tests do.
    pub fn reset(&mut self) {
        self.s = SEED;
    }

    /// One xorshift128 step (engine.gd:796 `rng_next`): t = x ^ (x << 11); x = y; y = z; z = w;
    /// w = (((w >> 11) ^ t) >> 8) ^ w ^ t (old w), all masked to 32 bits. Returns the new w.
    pub fn next(&mut self) -> u32 {
        let x = self.s[0];
        let t = x ^ (x << 11);
        let w = self.s[3];
        let nw = (((w >> 11) ^ t) >> 8) ^ w ^ t;
        self.s = [self.s[1], self.s[2], w, nw];
        nw
    }

    /// 1403b5fb0 (engine.gd:806 `rng_float`): lo + range * (r & 0xffff) / 65535.
    pub fn float(&mut self, lo: f64, range: f64) -> f64 {
        let r = self.next();
        lo + (range * f64::from(r & 0xffff)) / 65535.0
    }

    /// Uniform [0, 1] of every curve-evaluator draw (engine.gd:812 `rng_unit`).
    pub fn unit(&mut self) -> f64 {
        f64::from(self.next() & 0xffff) / 65535.0
    }

    /// D2 helper U16 (engine.gd:4252 `spawn_u16`): one step, w & 0xffff.
    pub fn u16(&mut self) -> u32 {
        self.next() & 0xffff
    }

    /// Unit math/1403970e0 `rand_roll` (engine.gd:817): record mode > 2 draws nothing and gives 0; otherwise one step and
    /// the percent truncated toward zero (cvttss2si). Mode 0: 2u/65535 - 1; mode 1: u/65535; mode 2: u/65535 - 1.
    pub fn rand_roll(&mut self, mode: i32) -> i32 {
        if mode > 2 {
            return 0;
        }
        let mut f = f64::from(self.next() & 0xffff);
        match mode {
            0 => {
                f += f;
                ((f / 65535.0 - 1.0) * 100.0) as i32
            }
            1 => ((f / 65535.0 + 0.0) * 100.0) as i32,
            _ => ((f / 65535.0 - 1.0) * 100.0) as i32,
        }
    }

    /// `roll_of` (engine.gd:2959): `rand_roll` stored as the signed byte the ctor keeps.
    pub fn roll_of(&mut self, mode: i32) -> i32 {
        i8_of(self.rand_roll(mode) as i64)
    }

    /// `n` discarded `rand_roll(0)` draws (engine.gd:3446 `_burn0`, init_tex_rolls: 5 per UvSt set).
    pub fn burn0(&mut self, n: usize) {
        for _ in 0..n {
            self.rand_roll(0);
        }
    }

    /// D1 creation-probability test (engine.gd:4215-4216, emitter.gd:829-830): one step, `((r & 0xffff) * 100) >> 16 < pr`.
    pub fn chance(&mut self, percent: i32) -> bool {
        let r = self.next();
        ((((r & 0xffff) as i64) * 100) >> 16) < percent as i64
    }
}

/// `_i8` (engine.gd:2589): low byte as a signed value.
pub fn i8_of(v: i64) -> i32 {
    (v & 0xff) as u8 as i8 as i32
}

/// `_i16` (engine.gd:2593): low 16 bits as a signed value.
pub fn i16_of(v: i64) -> i32 {
    (v & 0xffff) as u16 as i16 as i32
}

/// D2 IDX(r, K) (engine.gd:4239 `spawn_idx`): i32 p = (r & 0xffff) * K wrapping in 32 bits; (p + ((p >> 31) & 0xffff)) >> 16
/// with arithmetic shifts.
pub fn spawn_idx(r: u32, k: i64) -> i64 {
    let p = (((r & 0xffff) as i64).wrapping_mul(k) & 0xffff_ffff) as u32 as i32 as i64;
    (p + ((p >> 31) & 0xffff)) >> 16
}

/// `rtrg_index` (engine.gd:5465-5467, unit time/1403be1e0): idx = (((max - min + 1) * (r & 0xffff)) >> 16) + min, with the
/// compiled `+0xffff` rounding of a negative product. 64-bit product as in GDScript (no 32-bit wrap there).
pub fn rtrg_index(mn: i64, mx: i64, r: u32) -> i64 {
    let p = (mx - mn + 1) * i64::from(r & 0xffff);
    (if p < 0 { (p + 0xffff) >> 16 } else { p >> 16 }) + mn
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_draws_from_the_seed() {
        // Hand computation of rng_next from SEED (x = 0x075bcd15, w = 0x05491333):
        // t = x ^ (x << 11) masked; nw = (((w >> 11) ^ t) >> 8) ^ w ^ t.
        let x: u64 = 0x075b_cd15;
        let t = (x ^ (x << 11)) & 0xffff_ffff;
        let w: u64 = 0x0549_1333;
        let nw = ((((w >> 11) ^ t) >> 8) ^ w ^ t) & 0xffff_ffff;
        let mut r = Rng::new();
        assert_eq!(r.next() as u64, nw);
        assert_eq!(r.s, [0x159a_55e5, 0x1f12_3bb5, 0x0549_1333, nw as u32]);
    }

    #[test]
    fn roll_modes() {
        let mut r = Rng::new();
        assert_eq!(r.rand_roll(3), 0);
        assert_eq!(r.s, SEED, "mode > 2 draws nothing");
        let mut a = Rng::new();
        let u = f64::from(a.next() & 0xffff);
        let mut b = Rng::new();
        assert_eq!(b.rand_roll(1), ((u / 65535.0) * 100.0) as i32);
        let mut c = Rng::new();
        assert_eq!(c.rand_roll(0), ((2.0 * u / 65535.0 - 1.0) * 100.0) as i32);
    }

    #[test]
    fn idx_wraps_like_i32() {
        assert_eq!(spawn_idx(0xffff, 1), 0);
        assert_eq!(spawn_idx(0x8000, 2), 1);
        // (0xffff * 0x10000) wraps to a negative i32: -65536 -> (-65536 + 0xffff) >> 16 = -1 >> ... = -1
        assert_eq!(spawn_idx(0xffff, 0x10000), ((-65536i64 + 0xffff) >> 16));
    }
}
