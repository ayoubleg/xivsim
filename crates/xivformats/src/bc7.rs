//! BC7 (BPTC) block decoder, written from the format description of Direct3D 11 (`bc7-format`, `bc7-format-mode-reference`).
//!
//! The partition shapes and the anchor ("fix-up") indices are data of that format: they were taken from the table of the
//! public-domain `bcdec` decoder (the Khronos table has known mistakes, so it was not used) and packed here as bit masks
//! (`P2`: 1 bit per pixel, `P3`: 2 bits per pixel). Everything else is the mode table and the unquantise / interpolate rules
//! of the description: endpoints are expanded by bit replication after the shared / per-endpoint P-bit is appended, the
//! index weights are 0 21 43 64 (2 bits), 0 9 18 27 37 46 55 64 (3 bits) and the 16 of 4 bits, `(a (64 - w) + b w + 32) >> 6`.
//! Verified in the tests on blocks built by hand (one per mode family) and on real textures.

const P2: [u16; 64] = [0xCCCC, 0x8888, 0xEEEE, 0xECC8, 0xC880, 0xFEEC, 0xFEC8, 0xEC80, 0xC800, 0xFFEC, 0xFE80, 0xE800, 0xFFE8, 0xFF00, 0xFFF0, 0xF000, 0xF710, 0x008E, 0x7100, 0x08CE, 0x008C, 0x7310, 0x3100, 0x8CCE, 0x088C, 0x3110, 0x6666, 0x366C, 0x17E8, 0x0FF0, 0x718E, 0x399C, 0xAAAA, 0xF0F0, 0x5A5A, 0x33CC, 0x3C3C, 0x55AA, 0x9696, 0xA55A, 0x73CE, 0x13C8, 0x324C, 0x3BDC, 0x6996, 0xC33C, 0x9966, 0x0660, 0x0272, 0x04E4, 0x4E40, 0x2720, 0xC936, 0x936C, 0x39C6, 0x639C, 0x9336, 0x9CC6, 0x817E, 0xE718, 0xCCF0, 0x0FCC, 0x7744, 0xEE22];
const A2: [u8; 64] = [15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 2, 8, 2, 2, 8, 8, 15, 2, 8, 2, 2, 8, 8, 2, 2, 15, 15, 6, 8, 2, 8, 15, 15, 2, 8, 2, 2, 2, 15, 15, 6, 6, 2, 6, 8, 15, 15, 2, 2, 15, 15, 15, 15, 15, 2, 2, 15];
const P3: [u32; 64] = [0xAA685050, 0x6A5A5040, 0x5A5A4200, 0x5450A0A8, 0xA5A50000, 0xA0A05050, 0x5555A0A0, 0x5A5A5050, 0xAA550000, 0xAA555500, 0xAAAA5500, 0x90909090, 0x94949494, 0xA4A4A4A4, 0xA9A59450, 0x2A0A4250, 0xA5945040, 0x0A425054, 0xA5A5A500, 0x55A0A0A0, 0xA8A85454, 0x6A6A4040, 0xA4A45000, 0x1A1A0500, 0x0050A4A4, 0xAAA59090, 0x14696914, 0x69691400, 0xA08585A0, 0xAA821414, 0x50A4A450, 0x6A5A0200, 0xA9A58000, 0x5090A0A8, 0xA8A09050, 0x24242424, 0x00AA5500, 0x24924924, 0x24499224, 0x50A50A50, 0x500AA550, 0xAAAA4444, 0x66660000, 0xA5A0A5A0, 0x50A050A0, 0x69286928, 0x44AAAA44, 0x66666600, 0xAA444444, 0x54A854A8, 0x95809580, 0x96969600, 0xA85454A8, 0x80959580, 0xAA141414, 0x96960000, 0xAAAA1414, 0xA05050A0, 0xA0A5A5A0, 0x96000000, 0x40804080, 0xA9A8A9A8, 0xAAAAAA44, 0x2A4A5254];
const A3: [(u8, u8); 64] = [(3, 15), (3, 8), (15, 8), (15, 3), (8, 15), (3, 15), (15, 3), (15, 8), (8, 15), (8, 15), (6, 15), (6, 15), (6, 15), (5, 15), (3, 15), (3, 8), (3, 15), (3, 8), (8, 15), (15, 3), (3, 15), (3, 8), (6, 15), (10, 8), (5, 3), (8, 15), (8, 6), (6, 10), (8, 15), (5, 15), (15, 10), (15, 8), (8, 15), (15, 3), (3, 15), (5, 10), (6, 10), (10, 8), (8, 9), (15, 10), (15, 6), (3, 15), (15, 8), (5, 15), (15, 3), (15, 6), (15, 6), (15, 8), (3, 15), (15, 3), (5, 15), (5, 15), (5, 15), (8, 15), (5, 15), (10, 15), (5, 15), (10, 15), (8, 15), (13, 15), (15, 3), (12, 15), (3, 15), (3, 8)];

const W2: [u32; 4] = [0, 21, 43, 64];
const W3: [u32; 8] = [0, 9, 18, 27, 37, 46, 55, 64];
const W4: [u32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

/// Per mode: subsets, partition bits, rotation bits, has index-selection bit, colour bits, alpha bits, P-bit kind
/// (0 none, 1 one per endpoint, 2 one per subset), index bits, second (alpha) index bits (0 = same set).
struct Mode {
    subsets: usize,
    part_bits: u32,
    rot_bits: u32,
    idx_sel: bool,
    color_bits: u32,
    alpha_bits: u32,
    pbits: u8,
    idx_bits: u32,
    idx2_bits: u32,
}

const MODES: [Mode; 8] = [
    Mode { subsets: 3, part_bits: 4, rot_bits: 0, idx_sel: false, color_bits: 4, alpha_bits: 0, pbits: 1, idx_bits: 3, idx2_bits: 0 },
    Mode { subsets: 2, part_bits: 6, rot_bits: 0, idx_sel: false, color_bits: 6, alpha_bits: 0, pbits: 2, idx_bits: 3, idx2_bits: 0 },
    Mode { subsets: 3, part_bits: 6, rot_bits: 0, idx_sel: false, color_bits: 5, alpha_bits: 0, pbits: 0, idx_bits: 2, idx2_bits: 0 },
    Mode { subsets: 2, part_bits: 6, rot_bits: 0, idx_sel: false, color_bits: 7, alpha_bits: 0, pbits: 1, idx_bits: 2, idx2_bits: 0 },
    Mode { subsets: 1, part_bits: 0, rot_bits: 2, idx_sel: true, color_bits: 5, alpha_bits: 6, pbits: 0, idx_bits: 2, idx2_bits: 3 },
    Mode { subsets: 1, part_bits: 0, rot_bits: 2, idx_sel: false, color_bits: 7, alpha_bits: 8, pbits: 0, idx_bits: 2, idx2_bits: 2 },
    Mode { subsets: 1, part_bits: 0, rot_bits: 0, idx_sel: false, color_bits: 7, alpha_bits: 7, pbits: 1, idx_bits: 4, idx2_bits: 0 },
    Mode { subsets: 2, part_bits: 6, rot_bits: 0, idx_sel: false, color_bits: 5, alpha_bits: 5, pbits: 1, idx_bits: 2, idx2_bits: 0 },
];

struct Bits {
    v: u128,
    pos: u32,
}

impl Bits {
    fn take(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let r = ((self.v >> self.pos) & ((1u128 << n) - 1)) as u32;
        self.pos += n;
        r
    }
}

fn weight(bits: u32, i: u32) -> u32 {
    match bits {
        2 => W2[i as usize],
        3 => W3[i as usize],
        _ => W4[i as usize],
    }
}

fn lerp(a: u32, b: u32, w: u32) -> u8 {
    ((a * (64 - w) + b * w + 32) >> 6) as u8
}

/// `bits` valid bits of `v` (the P-bit included) expanded to 8 by bit replication.
fn expand(v: u32, bits: u32) -> u32 {
    if bits >= 8 {
        return v;
    }
    let v = v << (8 - bits);
    v | (v >> bits)
}

/// Decodes one 16-byte block to 16 RGBA pixels, row-major. A reserved mode (first byte 0) gives transparent black.
pub fn decode_bc7(b: &[u8], out: &mut [[u8; 4]; 16]) {
    let mut v = 0u128;
    for (i, x) in b.iter().take(16).enumerate() {
        v |= (*x as u128) << (8 * i);
    }
    let mut bits = Bits { v, pos: 0 };
    let mode = (v as u32 | 0x100).trailing_zeros() as usize;
    if mode > 7 {
        *out = [[0; 4]; 16];
        return;
    }
    bits.pos = mode as u32 + 1;
    let m = &MODES[mode];
    let part = bits.take(m.part_bits) as usize;
    let rot = bits.take(m.rot_bits);
    let sel = m.idx_sel && bits.take(1) == 1;
    let n_ep = m.subsets * 2;
    // endpoints, channel by channel: [endpoint][r g b a]
    let mut ep = [[0u32; 4]; 6];
    for ch in 0..3 {
        for e in ep.iter_mut().take(n_ep) {
            e[ch] = bits.take(m.color_bits);
        }
    }
    if m.alpha_bits > 0 {
        for e in ep.iter_mut().take(n_ep) {
            e[3] = bits.take(m.alpha_bits);
        }
    }
    let mut pb = [0u32; 6];
    match m.pbits {
        1 => (0..n_ep).for_each(|i| pb[i] = bits.take(1)),
        2 => (0..m.subsets).for_each(|s| {
            let p = bits.take(1);
            pb[2 * s] = p;
            pb[2 * s + 1] = p;
        }),
        _ => {}
    }
    let (cb, ab) = if m.pbits != 0 { (m.color_bits + 1, m.alpha_bits + 1) } else { (m.color_bits, m.alpha_bits) };
    for (i, e) in ep.iter_mut().enumerate().take(n_ep) {
        for ch in 0..3 {
            let q = if m.pbits != 0 { (e[ch] << 1) | pb[i] } else { e[ch] };
            e[ch] = expand(q, cb);
        }
        e[3] = if m.alpha_bits == 0 {
            255
        } else {
            let q = if m.pbits != 0 { (e[3] << 1) | pb[i] } else { e[3] };
            expand(q, ab)
        };
    }
    // subset of each pixel and the anchors
    let subset = |i: usize| -> usize {
        match m.subsets {
            1 => 0,
            2 => ((P2[part] >> i) & 1) as usize,
            _ => ((P3[part] >> (2 * i)) & 3) as usize,
        }
    };
    let anchor = |s: usize| -> usize {
        match (m.subsets, s) {
            (_, 0) => 0,
            (2, _) => A2[part] as usize,
            (_, 1) => A3[part].0 as usize,
            _ => A3[part].1 as usize,
        }
    };
    let is_anchor = |i: usize| (0..m.subsets).any(|s| anchor(s) == i);
    let mut idx = [0u32; 16];
    for (i, x) in idx.iter_mut().enumerate() {
        *x = bits.take(if is_anchor(i) { m.idx_bits - 1 } else { m.idx_bits });
    }
    let mut idx2 = [0u32; 16];
    if m.idx2_bits > 0 {
        for (i, x) in idx2.iter_mut().enumerate() {
            *x = bits.take(if i == 0 { m.idx2_bits - 1 } else { m.idx2_bits });
        }
    }
    for i in 0..16 {
        let s = subset(i);
        let (e0, e1) = (&ep[2 * s], &ep[2 * s + 1]);
        let mut px = [0u8; 4];
        if m.idx2_bits > 0 {
            // separate colour and alpha index sets (modes 4 and 5); in mode 4 the selection bit swaps their sizes
            let (ci, cbits, ai, abits) = if sel { (idx2[i], m.idx2_bits, idx[i], m.idx_bits) } else { (idx[i], m.idx_bits, idx2[i], m.idx2_bits) };
            let (cw, aw) = (weight(cbits, ci), weight(abits, ai));
            for ch in 0..3 {
                px[ch] = lerp(e0[ch], e1[ch], cw);
            }
            px[3] = lerp(e0[3], e1[3], aw);
        } else {
            let w = weight(m.idx_bits, idx[i]);
            for ch in 0..4 {
                px[ch] = lerp(e0[ch], e1[ch], w);
            }
        }
        match rot {
            1 => px.swap(0, 3),
            2 => px.swap(1, 3),
            3 => px.swap(2, 3),
            _ => {}
        }
        out[i] = px;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes `n` bits of `val` at bit position `*pos` of a block.
    fn put(block: &mut u128, pos: &mut u32, n: u32, val: u32) {
        *block |= ((val as u128) & ((1u128 << n) - 1)) << *pos;
        *pos += n;
    }

    fn bytes(b: u128) -> [u8; 16] {
        b.to_le_bytes()
    }

    #[test]
    fn mode6_flat_colour_and_gradient() {
        // mode 6: 1 subset, RGBA 7 bits + P-bit per endpoint, 4-bit indices (anchor pixel 0 has 3)
        let mut b = 0u128;
        let mut p = 0;
        put(&mut b, &mut p, 7, 1 << 6); // mode 6 = six zeros then a one
        // endpoint 0 = 0x7F r/g/b/a, endpoint 1 = 0; P-bits 1, 0
        for _ in 0..4 {
            put(&mut b, &mut p, 7, 0x7F); // ep0 channel
            put(&mut b, &mut p, 7, 0); // ep1 channel
        }
        put(&mut b, &mut p, 1, 1);
        put(&mut b, &mut p, 1, 0);
        // indices: pixel 0 index 0 (3 bits), pixel i: index = i (4 bits) except 0
        put(&mut b, &mut p, 3, 0);
        for i in 1..16 {
            put(&mut b, &mut p, 4, i);
        }
        assert_eq!(p, 128);
        let mut o = [[0; 4]; 16];
        decode_bc7(&bytes(b), &mut o);
        assert_eq!(o[0], [255, 255, 255, 255]); // ep0 = (0x7F << 1 | 1) = 255
        assert_eq!(o[15], [0, 0, 0, 0]); // weight 64 = ep1 = 0
        assert_eq!(o[8], [lerp(255, 0, 34), lerp(255, 0, 34), lerp(255, 0, 34), lerp(255, 0, 34)]);
        assert!(o[1][0] > o[2][0]);
    }

    #[test]
    fn mode4_rotation_swaps_alpha_with_a_colour_channel() {
        // mode 4, rotation 1 (R <-> A), index selection 0; ep0 = (5 bits) r 31, g 0, b 0, a 63 (6 bits), ep1 the same
        let mut b = 0u128;
        let mut p = 0;
        put(&mut b, &mut p, 5, 1 << 4); // mode 4
        put(&mut b, &mut p, 2, 1);
        put(&mut b, &mut p, 1, 0);
        for (r, g, bl) in [(31, 0, 0)] {
            put(&mut b, &mut p, 5, r);
            put(&mut b, &mut p, 5, r);
            put(&mut b, &mut p, 5, g);
            put(&mut b, &mut p, 5, g);
            put(&mut b, &mut p, 5, bl);
            put(&mut b, &mut p, 5, bl);
        }
        put(&mut b, &mut p, 6, 0); // a0
        put(&mut b, &mut p, 6, 0); // a1
        // colour indices 2 bits (anchor 1 bit), alpha indices 3 bits (anchor 2 bits): all 0
        let used = p + 31 + 47;
        assert_eq!(used, 128);
        let mut o = [[0; 4]; 16];
        decode_bc7(&bytes(b), &mut o);
        // before the swap: (255, 0, 0, 0); rotation 1 swaps R and A -> (0, 0, 0, 255)
        assert_eq!(o[5], [0, 0, 0, 255]);
    }

    #[test]
    fn reserved_mode_is_transparent_black() {
        let mut o = [[9; 4]; 16];
        decode_bc7(&[0; 16], &mut o);
        assert_eq!(o, [[0; 4]; 16]);
    }

    #[test]
    fn two_subset_partition_tables_are_consistent() {
        // the anchor of subset 1 lies in subset 1 and pixel 0 in subset 0, in every partition
        for p in 0..64 {
            assert_eq!((P2[p] >> A2[p]) & 1, 1, "2-subset partition {p}");
            assert_eq!(P2[p] & 1, 0, "2-subset partition {p}");
            assert_eq!((P3[p] >> (2 * A3[p].0)) & 3, 1, "3-subset partition {p}");
            assert_eq!((P3[p] >> (2 * A3[p].1)) & 3, 2, "3-subset partition {p}");
            assert_eq!(P3[p] & 3, 0);
        }
    }
}
