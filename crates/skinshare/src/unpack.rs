//! Decoding of a file served out of a hosted pack (docs/tech/skin-share.md section 9). The Worker sends the bytes AS STORED in the
//! archive with `x-skin-codec: stored | zstd` and `x-skin-size` (the decoded size); the client decodes here, then checks the hash
//! with [`crate::guard::check_file`]. The announced size is a CLAIM, never an allocation: the decoder reads through a limit of
//! `announced + 1` bytes, so a tiny frame that expands to gigabytes (a decompression bomb) stops after one byte over the
//! announcement, and a frame that asks for a huge window is refused at its header. Nothing here allocates the announced size up front.

use crate::guard::{Reason, Violation};
use std::io::Read;

/// The `x-skin-codec` of a hosted answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    Stored,
    Zstd,
}

impl Codec {
    pub fn parse(s: &str) -> Option<Codec> {
        match s {
            "stored" => Some(Codec::Stored),
            "zstd" => Some(Codec::Zstd),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum UnpackError {
    /// fewer bytes than announced on the wire: a cut link, nothing is counted against anybody
    Transport,
    Violation(Violation),
}

fn bad(reason: Reason, detail: impl Into<String>) -> UnpackError {
    UnpackError::Violation(Violation { reason, detail: detail.into() })
}

/// Decodes `stored` into at most `announced` bytes. `cap` is the largest file the profile accepts (the caller passes
/// `FileKind::max_size` or the skin profile's limit).
pub fn unpack(codec: Codec, stored: &[u8], announced: u32, cap: u32) -> Result<Vec<u8>, UnpackError> {
    if announced > cap {
        return Err(bad(Reason::TooBigAnnounced, format!("announced {announced}, limit {cap}")));
    }
    match codec {
        Codec::Stored => {
            if stored.len() as u64 > announced as u64 {
                return Err(bad(Reason::LargerThanAnnounced, format!("{} bytes for {announced} announced", stored.len())));
            }
            if (stored.len() as u64) < announced as u64 {
                return Err(UnpackError::Transport);
            }
            Ok(stored.to_vec())
        }
        Codec::Zstd => {
            // an honest frame is smaller than its content plus a few bytes of framing
            if stored.len() as u64 > cap as u64 + 1024 {
                return Err(bad(Reason::TooBigAnnounced, format!("{} stored bytes", stored.len())));
            }
            // the window the frame asks for is bounded by the cap too: the decoder does not reserve more
            let mut dec = ruzstd::decoding::StreamingDecoder::new_with_max_window_size(stored, (cap as u64).max(1 << 17)).map_err(|e| bad(Reason::ParseFailed, format!("zstd header: {e}")))?;
            let mut out = Vec::with_capacity(announced.min(1 << 20) as usize);
            // one byte more than announced is enough to know the frame lies; the rest is never produced
            dec.by_ref().take(announced as u64 + 1).read_to_end(&mut out).map_err(|e| bad(Reason::ParseFailed, format!("zstd: {e}")))?;
            if out.len() as u64 > announced as u64 {
                return Err(bad(Reason::Bomb, format!("the frame decodes past the {announced} bytes announced")));
            }
            if (out.len() as u64) < announced as u64 {
                return Err(bad(Reason::ParseFailed, format!("{} bytes decoded for {announced} announced", out.len())));
            }
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A zstd frame made of `blocks` RLE blocks of 128 KiB each, all `byte`. 4 bytes of input per 128 KiB of output.
    fn rle_frame(blocks: usize, byte: u8) -> Vec<u8> {
        let mut f = vec![0x28, 0xB5, 0x2F, 0xFD, 0x00, 0x38]; // magic, descriptor (no size, no checksum), window 128 KiB
        for i in 0..blocks {
            let last = (i + 1 == blocks) as u32;
            let header = (131_072u32 << 3) | (1 << 1) | last; // size, type RLE, last flag
            f.extend_from_slice(&header.to_le_bytes()[..3]);
            f.push(byte);
        }
        f
    }

    #[test]
    fn an_honest_frame_decodes_to_its_announced_size() {
        let f = rle_frame(1, 7);
        assert_eq!(unpack(Codec::Zstd, &f, 131_072, 8 << 20).unwrap(), vec![7u8; 131_072]);
        assert_eq!(unpack(Codec::Stored, b"abc", 3, 10).unwrap(), b"abc");
        assert_eq!(Codec::parse("zstd"), Some(Codec::Zstd));
        assert_eq!(Codec::parse("gzip"), None);
    }

    #[test]
    fn a_decompression_bomb_stops_at_the_announced_size() {
        // 40 000 blocks: 160 KB of input, 5.2 GB of output if it were read to the end (it is not: the test would not finish)
        let f = rle_frame(40_000, 0);
        assert!(f.len() < 200_000);
        match unpack(Codec::Zstd, &f, 1000, 8 << 20) {
            Err(UnpackError::Violation(v)) => assert_eq!(v.reason, Reason::Bomb),
            o => panic!("{o:?}"),
        }
        assert!(Reason::Bomb.malicious());
        // an announcement within the cap that the frame overruns by a single block is a bomb as well
        match unpack(Codec::Zstd, &rle_frame(2, 1), 131_072, 8 << 20) {
            Err(UnpackError::Violation(v)) => assert_eq!(v.reason, Reason::Bomb),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn the_announced_size_is_never_allocated_unchecked() {
        // announced over the cap: refused before any decoding or allocation (4 GiB would not fit in a u32 size that big anyway)
        match unpack(Codec::Zstd, &rle_frame(1, 0), 4_000_000_000, 8 << 20) {
            Err(UnpackError::Violation(v)) => assert_eq!(v.reason, Reason::TooBigAnnounced),
            o => panic!("{o:?}"),
        }
        // announced at the cap, a frame that holds one block: shorter than announced, nothing near 8 MiB was needed to find out
        match unpack(Codec::Zstd, &rle_frame(1, 0), 8 << 20, 8 << 20) {
            Err(UnpackError::Violation(v)) => assert_eq!(v.reason, Reason::ParseFailed),
            o => panic!("{o:?}"),
        }
        // a frame whose header asks for a 2 GiB window (window byte exponent 21: 2^31) is refused at the header
        let mut f = vec![0x28, 0xB5, 0x2F, 0xFD, 0x00, 21 << 3];
        f.extend_from_slice(&[1, 0, 0, 0]);
        match unpack(Codec::Zstd, &f, 1000, 8 << 20) {
            Err(UnpackError::Violation(v)) => assert_eq!(v.reason, Reason::ParseFailed),
            o => panic!("{o:?}"),
        }
        // far more stored bytes than any file of the cap can need
        match unpack(Codec::Zstd, &vec![0u8; (8 << 20) + 2048], 100, 8 << 20) {
            Err(UnpackError::Violation(v)) => assert_eq!(v.reason, Reason::TooBigAnnounced),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn stored_bytes_longer_than_announced_are_a_violation_shorter_is_a_cut_link() {
        assert!(matches!(unpack(Codec::Stored, &[0; 11], 10, 100), Err(UnpackError::Violation(v)) if v.reason == Reason::LargerThanAnnounced));
        assert_eq!(unpack(Codec::Stored, &[0; 9], 10, 100), Err(UnpackError::Transport));
    }

    #[test]
    fn garbage_is_a_parse_failure_not_a_panic() {
        assert!(matches!(unpack(Codec::Zstd, b"not zstd at all", 10, 100), Err(UnpackError::Violation(v)) if v.reason == Reason::ParseFailed));
        let mut f = rle_frame(1, 3);
        f.truncate(f.len() - 2); // cut inside the block
        assert!(matches!(unpack(Codec::Zstd, &f, 131_072, 8 << 20), Err(UnpackError::Violation(_))));
    }
}
