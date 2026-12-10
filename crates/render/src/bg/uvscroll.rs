//! `bguvscroll.shpk`: the bg surface whose UV coordinates slide with time (docs/tech/decor-re/uvscroll.md, read from the
//! shader's disassembly). In TEA: `d2a0_a8_roll4` x4 and `d2az_p2_bos05` x24 (phase 2).
//!
//! The vertex shader writes `uv' = uv + T * C` (`C` = the material constant `0x9A696A17`, `g_MaterialParameter[8]`,
//! `xy` for the first UV set); the pixel shader then samples `uv_n = uv' * c2`, `uv_s = uv' * c2 * c1`,
//! `uv_d = uv' * c2 * c0` with `c0..c2` the constants `0xA5D02C52`, `0x8D03A782`, `0xBB99CF76` (normal, specular,
//! diffuse maps). Everything but `T` comes from the `.mtrl`; `T` is in [`UvScrollHost`].

use bevy::prelude::*;

pub mod ids {
    pub const PACKAGE: &str = "bguvscroll.shpk";
    /// `g_MaterialParameter[8]`: scroll speed (xy first UV set, zw second), `(0, 1, 0, 1)` on `d2a0_a0_uvsc1a`
    pub const CONST_SPEED: u32 = 0x9A69_6A17;
    /// `g_MaterialParameter[0]`: UV factor of the diffuse map
    pub const CONST_UV_DIFFUSE: u32 = 0xA5D0_2C52;
    /// `g_MaterialParameter[1]`: UV factor of the specular map
    pub const CONST_UV_SPEC: u32 = 0x8D03_A782;
    /// `g_MaterialParameter[2]`: UV factor common to the three maps
    pub const CONST_UV_COMMON: u32 = 0xBB99_CF76;
}

/// What the shader reads and the game's host fills, no file holds: ONE place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UvScrollHost {
    /// `T` = `m_WavingAnimTime` (`g_InstancingData` element, offset 52 of `BGInstanceData`), as a multiple of the decor
    /// clock in seconds. OPEN, hypothesis (accepted): `T` is time in seconds, so 1.0. The writer in the game was not
    /// found; the real unit and origin are unknown (decor-re/uvscroll.md S3).
    pub time_is_seconds: f32,
}

impl UvScrollHost {
    pub const ASSUMED: UvScrollHost = UvScrollHost { time_is_seconds: 1.0 };
}

/// The constants of one `bguvscroll` material, as the `.mtrl` holds them (missing = the neutral value).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UvScrollConsts {
    /// `0x9A696A17`, first UV set (xy)
    pub speed: [f32; 2],
    /// `0xA5D02C52`, `0x8D03A782`, `0xBB99CF76` (xy)
    pub uv_diffuse: [f32; 2],
    pub uv_spec: [f32; 2],
    pub uv_common: [f32; 2],
}

impl UvScrollConsts {
    pub fn from_mtrl(get: impl Fn(u32) -> Option<Vec<f32>>) -> UvScrollConsts {
        let xy = |id: u32, d: f32| -> [f32; 2] {
            let v = get(id).unwrap_or_default();
            [v.first().copied().unwrap_or(d), v.get(1).copied().unwrap_or(d)]
        };
        UvScrollConsts { speed: xy(ids::CONST_SPEED, 0.0), uv_diffuse: xy(ids::CONST_UV_DIFFUSE, 1.0), uv_spec: xy(ids::CONST_UV_SPEC, 1.0), uv_common: xy(ids::CONST_UV_COMMON, 1.0) }
    }

    /// `(uv_d factor, uv_n factor)`: `c2 * c0` and `c2` (x y z w), the diffuse and the normal map.
    pub fn diffuse_normal(&self) -> Vec4 {
        let (c, d) = (self.uv_common, self.uv_diffuse);
        Vec4::new(c[0] * d[0], c[1] * d[1], c[0], c[1])
    }

    /// `c2 * c1` (x y), the specular map; zw unused.
    pub fn spec(&self) -> Vec4 {
        let (c, s) = (self.uv_common, self.uv_spec);
        Vec4::new(c[0] * s[0], c[1] * s[1], 0.0, 0.0)
    }

    /// `(speed.xy, 0, T)`: what `BgParams::scroll` holds, with `T = 0` until the clock is written.
    pub fn scroll(&self) -> Vec4 {
        Vec4::new(self.speed[0], self.speed[1], 0.0, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factors_follow_the_disassembly() {
        let c = UvScrollConsts { speed: [0.0, 1.0], uv_diffuse: [2.0, 3.0], uv_spec: [5.0, 7.0], uv_common: [11.0, 13.0] };
        assert_eq!(c.diffuse_normal(), Vec4::new(22.0, 39.0, 11.0, 13.0));
        assert_eq!(c.spec().truncate().truncate(), Vec2::new(55.0, 91.0));
        assert_eq!(c.scroll(), Vec4::new(0.0, 1.0, 0.0, 0.0));
    }

    #[test]
    fn missing_constants_are_neutral() {
        let c = UvScrollConsts::from_mtrl(|_| None);
        assert_eq!(c.speed, [0.0, 0.0]);
        assert_eq!(c.diffuse_normal(), Vec4::ONE);
    }
}
