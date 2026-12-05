//! Little-endian reads from byte slices (all game formats here are little-endian, x86 layout).
//! Reads past the end return `None`; the readers decide what a short field means.

#[inline]
pub fn u8_at(d: &[u8], off: usize) -> Option<u8> {
    d.get(off).copied()
}
#[inline]
pub fn u16_at(d: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(off..off + 2)?.try_into().ok()?))
}
#[inline]
pub fn i16_at(d: &[u8], off: usize) -> Option<i16> {
    Some(i16::from_le_bytes(d.get(off..off + 2)?.try_into().ok()?))
}
#[inline]
pub fn u32_at(d: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(off..off + 4)?.try_into().ok()?))
}
#[inline]
pub fn i32_at(d: &[u8], off: usize) -> Option<i32> {
    Some(i32::from_le_bytes(d.get(off..off + 4)?.try_into().ok()?))
}
#[inline]
pub fn f32_at(d: &[u8], off: usize) -> Option<f32> {
    Some(f32::from_le_bytes(d.get(off..off + 4)?.try_into().ok()?))
}

/// IEEE 754 binary16 to binary32. Exact for every input (normals, subnormals, infinities, NaN payload kept in the
/// high mantissa bits), like .NET `(float)BitConverter.ToHalf` used by the C# exporter (AvfxMesh.cs:49).
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h as u32) & 0x8000) << 16;
    let exp = ((h >> 10) & 0x1f) as u32;
    let man = (h & 0x3ff) as u32;
    let bits = match (exp, man) {
        (0, 0) => sign,
        (0, m) => {
            // subnormal: normalise the mantissa
            let mut e: i32 = 127 - 15 + 1;
            let mut m = m;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            sign | ((e as u32) << 23) | ((m & 0x3ff) << 13)
        }
        (0x1f, m) => sign | 0x7f80_0000 | (m << 13),
        (e, m) => sign | ((e + 127 - 15) << 23) | (m << 13),
    };
    f32::from_bits(bits)
}

#[inline]
pub fn f16_at(d: &[u8], off: usize) -> Option<f32> {
    u16_at(d, off).map(f16_to_f32)
}

/// Hex in upper case, as .NET `Convert.ToHexString` (used by the C# raw dump).
pub fn hex_upper(d: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789ABCDEF";
    let mut s = String::with_capacity(d.len() * 2);
    for b in d {
        s.push(H[(b >> 4) as usize] as char);
        s.push(H[(b & 15) as usize] as char);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_conversion() {
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0xc000), -2.0);
        assert_eq!(f16_to_f32(0x7bff), 65504.0);
        assert_eq!(f16_to_f32(0x0001), 5.960_464_5e-8); // smallest subnormal = 2^-24
        assert_eq!(f16_to_f32(0x03ff), 1023.0 / 16_777_216.0); // largest subnormal = 1023 x 2^-24
        assert_eq!(f16_to_f32(0x8000).to_bits(), 0x8000_0000);
        assert!(f16_to_f32(0x7c00).is_infinite());
        assert!(f16_to_f32(0x7e00).is_nan());
        // positive finite halves map to strictly increasing floats, negatives mirror them
        for h in 1u16..0x7c00 {
            assert!(f16_to_f32(h) > f16_to_f32(h - 1));
            assert_eq!(f16_to_f32(h | 0x8000), -f16_to_f32(h));
        }
    }

    #[test]
    fn hex() {
        assert_eq!(hex_upper(&[0x6e, 0x00, 0xff]), "6E00FF");
    }
}
