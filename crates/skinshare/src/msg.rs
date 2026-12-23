//! Session-side messages of the appearance sharing: a frame of its own, versioned, that a peer who does not know it ignores.
//!
//! Frame = `b"SK"`, version (u16 LE), kind (u16 LE), postcard body. [`decode`] never fails loudly: a frame of a newer
//! version, of an unknown kind, or not a skin frame at all comes back as a value to ignore. And a peer that did not announce the
//! capability (an old program) is never sent one (docs/tech/skin-share.md section 2.6): [`CAPABILITY`] travels in the version
//! text both sides already exchange (`Hello.app_version`, `Welcome.host_app_version`), which the old code does not read.

use crate::guard::Reason;
use crate::hash::Hash;
use crate::manifest::{KindTag, Manifest};
use serde::{Deserialize, Serialize};

/// Version of the frames of this module.
pub const FRAME_VERSION: u16 = 1;
/// The word a program that speaks this protocol adds to its version text (`"0.0.1 skin/1"`).
pub const CAPABILITY: &str = "skin/1";
const MAGIC: [u8; 2] = *b"SK";

/// Largest frame accepted (a manifest of 400 files is about 45 KiB; the relay's guest limit is 256 KiB).
pub const MAX_FRAME: usize = 128 << 10;

/// Appends the capability to a version text.
pub fn with_capability(app_version: &str) -> String {
    if parse_capability(app_version).is_some() {
        app_version.to_string()
    } else {
        format!("{app_version} {CAPABILITY}").trim().to_string()
    }
}

/// The skin protocol version a peer announced in its version text, if any (`skin/N`, the highest it can speak).
pub fn parse_capability(app_version: &str) -> Option<u16> {
    app_version.split_whitespace().filter_map(|w| w.strip_prefix("skin/")?.parse::<u16>().ok()).max()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefuseReason {
    TooBig,
    BadManifest,
    RateLimited,
    Disabled,
}

/// Kinds are numbered by hand: a number is never reused and never changes meaning.
///
/// The fields marked `serde(skip)` are the TAIL of a frame body (docs/tech/skin-share.md section 15.5): they are written after the
/// positional body by [`encode`] and read after it by [`decode`]. A program that does not know them decodes the positional part and
/// ignores the remaining bytes (`postcard::from_bytes`), a frame without them decodes with the default: nothing breaks in either direction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkinMsg {
    /// kind 1, player -> host: "this is my appearance" (the manifest; the files go to the cache server, not through the relay).
    /// `kind` = the announced type and version (tail); `None` = the game's current appearance.
    Announce {
        manifest: Manifest,
        #[serde(skip)]
        kind: Option<KindTag>,
    },
    /// kind 2, host -> everybody who speaks the protocol: the appearance of `player` (a client id; the appearance belongs to the person, not to the seat).
    /// `kind` = the type the host kept with the announcement (tail).
    PlayerSkin {
        player: u32,
        manifest_id: Hash,
        manifest: Manifest,
        #[serde(skip)]
        kind: Option<KindTag>,
    },
    /// kind 3, player -> host (-> everybody): source information. On-demand senders advertise it before any transfer.
    /// `sourced` (tail) = the files of the manifest the sender does NOT send, because they are files of a hosted pack (the 8.0
    /// character files): a viewer who finds one missing on the server settles for its fallback (section 15.5).
    Uploaded {
        manifest_id: Hash,
        #[serde(skip)]
        sourced: Vec<Hash>,
    },
    /// kind 4, host -> everybody: `player` went back to the default appearance (or left).
    Cleared { player: u32 },
    /// kind 5, a viewer -> host -> owner: these files are missing locally and on the server. Please deposit them.
    Resend { manifest_id: Hash, hashes: Vec<Hash> },
    /// kind 6, host -> player: the announcement was not accepted.
    Refused { manifest_id: Hash, reason: RefuseReason },
    /// kind 7, a viewer -> host: "the appearance of `player` does not conform" (the file check refused it). The host sends the
    /// player back to the default appearance for everybody (`Cleared`) and keeps the report for its interface. A viewer
    /// can only report the appearance the host holds for that player (`manifest_id` must match).
    Flag { player: u32, manifest_id: Hash, reason: Reason },
}

impl SkinMsg {
    pub fn kind(&self) -> u16 {
        match self {
            SkinMsg::Announce { .. } => 1,
            SkinMsg::PlayerSkin { .. } => 2,
            SkinMsg::Uploaded { .. } => 3,
            SkinMsg::Cleared { .. } => 4,
            SkinMsg::Resend { .. } => 5,
            SkinMsg::Refused { .. } => 6,
            SkinMsg::Flag { .. } => 7,
        }
    }
}

pub fn encode(msg: &SkinMsg) -> Vec<u8> {
    let body = postcard::to_allocvec(msg).expect("skin message is encodable");
    let mut out = Vec::with_capacity(6 + body.len());
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&FRAME_VERSION.to_le_bytes());
    out.extend_from_slice(&msg.kind().to_le_bytes());
    out.extend_from_slice(&body);
    match msg {
        SkinMsg::Announce { kind: Some(k), .. } | SkinMsg::PlayerSkin { kind: Some(k), .. } => out.extend_from_slice(&postcard::to_allocvec(k).expect("tag is encodable")),
        SkinMsg::Uploaded { sourced, .. } if !sourced.is_empty() => out.extend_from_slice(&postcard::to_allocvec(sourced).expect("list is encodable")),
        _ => {}
    }
    out
}

/// The tag of a frame whose tail is not readable (a newer program wrote something longer or different): a kind that no version knows,
/// so the receiver shows the default character and says so, and nothing fails.
const UNREADABLE_TAG: KindTag = KindTag { kind: 255, format: 0, schema: u16::MAX };

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decoded {
    Msg(SkinMsg),
    /// a skin frame of a version or kind this program does not know: ignore it
    Unknown { version: u16, kind: u16 },
    /// a skin frame of a known version and kind whose body does not decode, or that is too big: ignore it (and count it as abuse if you like)
    Malformed,
    /// not a skin frame: someone else's message
    NotSkin,
}

pub fn decode(bytes: &[u8]) -> Decoded {
    if bytes.len() < 6 || bytes[..2] != MAGIC {
        return Decoded::NotSkin;
    }
    let version = u16::from_le_bytes([bytes[2], bytes[3]]);
    let kind = u16::from_le_bytes([bytes[4], bytes[5]]);
    if version != FRAME_VERSION || !(1..=7).contains(&kind) {
        return Decoded::Unknown { version, kind };
    }
    if bytes.len() > MAX_FRAME {
        return Decoded::Malformed;
    }
    match postcard::take_from_bytes::<SkinMsg>(&bytes[6..]) {
        Ok((mut m, tail)) if m.kind() == kind => {
            if !tail.is_empty() {
                match &mut m {
                    SkinMsg::Announce { kind, .. } | SkinMsg::PlayerSkin { kind, .. } => *kind = Some(postcard::from_bytes::<KindTag>(tail).unwrap_or(UNREADABLE_TAG)),
                    SkinMsg::Uploaded { sourced, .. } => {
                        // a list that does not decode, or is longer than a manifest can be, is dropped: the viewer then waits as it always did
                        if let Ok(list) = postcard::from_bytes::<Vec<Hash>>(tail) {
                            if list.len() <= 4096 {
                                *sourced = list;
                            }
                        }
                    }
                    _ => {}
                }
            }
            Decoded::Msg(m)
        }
        _ => Decoded::Malformed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_foreign_frames_are_ignorable() {
        let m = SkinMsg::Resend { manifest_id: Hash::of(b"m"), hashes: vec![Hash::of(b"a")] };
        assert_eq!(decode(&encode(&m)), Decoded::Msg(m.clone()));
        let mut newer = encode(&m);
        newer[2] = 2;
        assert_eq!(decode(&newer), Decoded::Unknown { version: 2, kind: 5 });
        let mut other_kind = encode(&m);
        other_kind[4] = 99;
        assert_eq!(decode(&other_kind), Decoded::Unknown { version: 1, kind: 99 });
        assert_eq!(decode(b"\x01\x02\x03 a regular session message"), Decoded::NotSkin);
        assert_eq!(decode(b"SK"), Decoded::NotSkin);
        let flag = SkinMsg::Flag { player: 3, manifest_id: Hash::of(b"m"), reason: Reason::Bomb };
        assert_eq!(decode(&encode(&flag)), Decoded::Msg(flag));
        let mut bad = encode(&m);
        bad.truncate(8);
        assert_eq!(decode(&bad), Decoded::Malformed);
        let mut mismatch = encode(&m);
        mismatch[4] = 3; // says Uploaded, body is a Resend
        assert_eq!(decode(&mismatch), Decoded::Malformed);
    }

    fn man() -> Manifest {
        use crate::manifest::{ManifestFile, MANIFEST_VERSION};
        Manifest { version: MANIFEST_VERSION, description: "{}".into(), files: vec![ManifestFile { path: "chara/a/x.mdl".into(), size: 4, sha256: Hash::of(b"x") }] }
    }

    /// The shapes of the three frames as the program BEFORE the type tag read them (positional only, trailing bytes ignored).
    #[derive(Debug, PartialEq, Deserialize)]
    enum Before {
        Announce { manifest: Manifest },
        PlayerSkin { player: u32, manifest_id: Hash, manifest: Manifest },
        Uploaded { manifest_id: Hash },
    }

    #[test]
    fn the_announced_type_is_a_tail_that_an_old_peer_ignores_and_a_missing_tail_is_the_current_appearance() {
        use crate::manifest::AppearanceKind;
        let tag = AppearanceKind::Game80.tag();
        let m = SkinMsg::Announce { manifest: man(), kind: Some(tag) };
        let bytes = encode(&m);
        assert_eq!(decode(&bytes), Decoded::Msg(m.clone()), "the tag round-trips");
        // an old peer reads the positional body and ignores the tail
        let old: Before = postcard::from_bytes(&bytes[6..]).expect("old peer decodes it");
        assert_eq!(old, Before::Announce { manifest: man() });
        let relayed = SkinMsg::PlayerSkin { player: 7, manifest_id: man().id(), manifest: man(), kind: Some(AppearanceKind::ConvertedSkin { format: 1 }.tag()) };
        let old: Before = postcard::from_bytes(&encode(&relayed)[6..]).expect("old peer decodes it");
        assert_eq!(old, Before::PlayerSkin { player: 7, manifest_id: man().id(), manifest: man() });
        // a frame written without the tag (an old peer) decodes with no kind: the current appearance
        let untagged = SkinMsg::Announce { manifest: man(), kind: None };
        assert_eq!(decode(&encode(&untagged)), Decoded::Msg(untagged.clone()));
        assert_eq!(encode(&untagged).len() + 3, encode(&m).len(), "the tag is 3 bytes at the end of the body");
        // a tail a newer program wrote (a kind code of the future, longer) reads as a kind nobody knows, never as an error
        let mut future = encode(&untagged);
        future.extend_from_slice(&postcard::to_allocvec(&KindTag { kind: 9, format: 3, schema: 1 }).unwrap());
        future.extend_from_slice(b"fields of the future");
        let Decoded::Msg(SkinMsg::Announce { kind: Some(k), .. }) = decode(&future) else { panic!("decodes") };
        assert_eq!(AppearanceKind::from_tag(k), AppearanceKind::Unknown(9));
        // a tail that is not even a tag
        let mut junk = encode(&untagged);
        junk.push(0xFF);
        let Decoded::Msg(SkinMsg::Announce { kind: Some(k), .. }) = decode(&junk) else { panic!("decodes") };
        assert!(!AppearanceKind::from_tag(k).known());
        // a newer schema or a newer skin format is not known either
        assert!(!AppearanceKind::from_tag(KindTag { kind: crate::manifest::TAG_GAME, format: 0, schema: 2 }).known());
        assert!(!AppearanceKind::from_tag(KindTag { kind: crate::manifest::TAG_SKIN, format: 2, schema: 1 }).known());
        assert_eq!(AppearanceKind::from_tag(AppearanceKind::ConvertedSkin { format: 1 }.tag()), AppearanceKind::ConvertedSkin { format: 1 });
    }

    #[test]
    fn the_files_the_sender_does_not_send_travel_as_a_tail_of_uploaded() {
        let id = man().id();
        let list = vec![Hash::of(b"a"), Hash::of(b"b")];
        let m = SkinMsg::Uploaded { manifest_id: id, sourced: list };
        let bytes = encode(&m);
        assert_eq!(decode(&bytes), Decoded::Msg(m));
        assert_eq!(postcard::from_bytes::<Before>(&bytes[6..]).unwrap(), Before::Uploaded { manifest_id: id });
        let plain = SkinMsg::Uploaded { manifest_id: id, sourced: Vec::new() };
        assert_eq!(decode(&encode(&plain)), Decoded::Msg(plain));
        let mut junk = encode(&SkinMsg::Uploaded { manifest_id: id, sourced: Vec::new() });
        junk.extend_from_slice(&[0xFF, 0xFF, 0xFF]);
        assert_eq!(decode(&junk), Decoded::Msg(SkinMsg::Uploaded { manifest_id: id, sourced: Vec::new() }), "an unreadable list is dropped");
    }

    #[test]
    fn capability_travels_in_the_version_text() {
        assert_eq!(parse_capability("0.0.1"), None);
        assert_eq!(parse_capability(""), None);
        assert_eq!(parse_capability("0.0.1 skin/1"), Some(1));
        assert_eq!(parse_capability("0.0.2 skin/1 skin/3"), Some(3));
        assert_eq!(with_capability("0.0.1"), "0.0.1 skin/1");
        assert_eq!(with_capability("0.0.1 skin/1"), "0.0.1 skin/1");
        assert_eq!(with_capability(""), "skin/1");
    }
}
