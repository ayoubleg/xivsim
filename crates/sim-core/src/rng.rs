//! Per-key random streams (01 §13.2). Written here (no `rand`) so that no crate update can change a draw.

/// FNV-1a 64 bits: offset 0xcbf29ce484222325, prime 0x100000001b3.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Standard SplitMix64: state += 0x9E3779B97F4A7C15, then the mix.
pub fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Index in `0..count` drawn from the stream of `key` (rejection sampling: no modulo bias). `count == 0` -> 0.
pub fn draw_index(seed: u64, key: &str, count: u32) -> u32 {
    if count == 0 {
        return 0;
    }
    let mut s = seed ^ fnv1a64(key.as_bytes());
    let n = count as u64;
    let zone = (u64::MAX / n) * n;
    loop {
        let x = splitmix64(&mut s);
        if x < zone {
            return (x % n) as u32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a64_reference_vectors() {
        // Published FNV-1a 64 test vectors (Fowler/Noll/Vo reference table).
        assert_eq!(fnv1a64(b""), 0xcbf29ce484222325);
        assert_eq!(fnv1a64(b"a"), 0xaf63dc4c8601ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x85944171f73967e8);
    }

    #[test]
    fn splitmix64_reference_vector() {
        // SplitMix64 seeded with 0: first outputs of the reference implementation (Vigna, splitmix64.c).
        let mut s = 0u64;
        assert_eq!(splitmix64(&mut s), 0xe220a8397b1dcdaf);
        assert_eq!(splitmix64(&mut s), 0x6e789e6aa1b965f4);
        assert_eq!(splitmix64(&mut s), 0x06c45d188009454f);
    }

    #[test]
    fn draw_index_is_in_range_and_stable() {
        for count in 1..20u32 {
            for seed in 0..50u64 {
                let a = draw_index(seed, "p1_tornado1", count);
                assert!(a < count);
                assert_eq!(a, draw_index(seed, "p1_tornado1", count));
            }
        }
        // Different keys are independent streams: over many seeds they do not always agree.
        let same = (0..200u64).filter(|&s| draw_index(s, "a", 8) == draw_index(s, "b", 8)).count();
        assert!(same < 100);
    }

    #[test]
    fn draw_index_is_roughly_uniform() {
        let mut hist = [0u32; 8];
        for seed in 0..8000u64 {
            hist[draw_index(seed, "k", 8) as usize] += 1;
        }
        for h in hist {
            assert!((800..1200).contains(&h), "{hist:?}");
        }
    }
}
