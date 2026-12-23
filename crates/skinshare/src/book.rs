//! What the host remembers and decides (the host is authoritative): who announced which appearance, who speaks the protocol,
//! what to send to whom. It owns no socket: it takes messages and returns the messages to send. Plus the display rule of an appearance.

use crate::guard::Reason;
use crate::hash::Hash;
use crate::manifest::{AppearanceKind, KindTag, Manifest};
use crate::msg::{parse_capability, RefuseReason, SkinMsg};
use crate::Limits;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
struct Player {
    /// skin protocol version announced in the version text; absent = an old program
    cap: Option<u16>,
    manifest: Option<Manifest>,
    /// the type and version announced with the manifest (a frame without the tail: derived from the content), kept to replay and show
    tag: Option<KindTag>,
    uploaded: bool,
    /// the files the owner said it does not send (hosted pack files), replayed with `Uploaded`
    sourced: Vec<Hash>,
}

/// An addressed message: `to` = a client id, or `None` = every client that speaks the protocol.
#[derive(Clone, Debug, PartialEq)]
pub struct Out {
    pub to: Option<u32>,
    pub msg: SkinMsg,
}

/// Reports kept for the host's interface (oldest dropped).
const FLAGS_KEPT: usize = 32;

/// One report of a viewer who refused somebody's appearance (`SkinMsg::Flag`), kept for the host's interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlagReport {
    pub reporter: u32,
    pub player: u32,
    pub manifest_id: Hash,
    pub reason: Reason,
    /// the host's own finding at the announcement (its type does not fit its files): `reporter` is then the player itself
    pub by_host: bool,
}

#[derive(Debug)]
pub struct HostBook {
    lim: Limits,
    enabled: bool,
    players: BTreeMap<u32, Player>,
    flags: Vec<FlagReport>,
    reported: BTreeSet<(u32, Hash)>,
}

impl HostBook {
    /// `enabled` = the host's setting (the cache server may be off, or the host may refuse custom appearances).
    pub fn new(lim: Limits, enabled: bool) -> HostBook {
        HostBook { lim, enabled, players: BTreeMap::new(), flags: Vec::new(), reported: BTreeSet::new() }
    }

    /// The reports received since the last call.
    pub fn take_flags(&mut self) -> Vec<FlagReport> {
        std::mem::take(&mut self.flags)
    }

    /// A client joined; `app_version` is its `Hello.app_version`. Returns what to send it: the appearances already announced
    /// (only when it speaks the protocol; an old program gets nothing and shows the default characters).
    pub fn join(&mut self, client: u32, app_version: &str) -> Vec<Out> {
        let cap = parse_capability(app_version);
        self.players.insert(client, Player { cap, ..Player::default() });
        if cap.is_none() || !self.enabled {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (id, p) in &self.players {
            if let (Some(m), true) = (&p.manifest, *id != client) {
                out.push(Out { to: Some(client), msg: SkinMsg::PlayerSkin { player: *id, manifest_id: m.id(), manifest: m.clone(), kind: p.tag } });
                if p.uploaded {
                    out.push(Out { to: Some(client), msg: SkinMsg::Uploaded { manifest_id: m.id(), sourced: p.sourced.clone() } });
                }
            }
        }
        out
    }

    pub fn leave(&mut self, client: u32) -> Vec<Out> {
        match self.players.remove(&client) {
            Some(p) if p.manifest.is_some() => vec![Out { to: None, msg: SkinMsg::Cleared { player: client } }],
            _ => Vec::new(),
        }
    }

    fn speaks(&self, client: u32) -> bool {
        self.players.get(&client).is_some_and(|p| p.cap.is_some())
    }

    /// Messages that have to go to peers who do not speak the protocol are dropped by the caller with this check.
    pub fn may_receive(&self, client: u32) -> bool {
        self.enabled && self.speaks(client)
    }

    /// A skin message from a client. Returns what to send.
    pub fn on_message(&mut self, from: u32, msg: SkinMsg) -> Vec<Out> {
        if !self.speaks(from) {
            return Vec::new(); // an old program cannot have sent it: ignore
        }
        match msg {
            SkinMsg::Announce { manifest, kind } => {
                let id = manifest.id();
                if !self.enabled {
                    return vec![Out { to: Some(from), msg: SkinMsg::Refused { manifest_id: id, reason: RefuseReason::Disabled } }];
                }
                let announced = AppearanceKind::from_tag(kind.unwrap_or_else(|| manifest.appearance_kind().tag()));
                if let Err(e) = manifest.validate(&self.lim.for_kind(announced)) {
                    let reason = if matches!(e, crate::manifest::ManifestError::TooBig(..) | crate::manifest::ManifestError::FileTooBig(..) | crate::manifest::ManifestError::TooManyFiles(..)) { RefuseReason::TooBig } else { RefuseReason::BadManifest };
                    return vec![Out { to: Some(from), msg: SkinMsg::Refused { manifest_id: id, reason } }];
                }
                // the announced type against the content: an "appearance" that holds a converted skin's files, or the reverse, is
                // not conformant (the same finding is made by the viewers and by the cache server); a frame without a type = the content's own
                let tag = kind.unwrap_or_else(|| manifest.appearance_kind().tag());
                if !AppearanceKind::from_tag(tag).fits(&manifest) {
                    if self.flags.len() >= FLAGS_KEPT {
                        self.flags.remove(0);
                    }
                    self.flags.push(FlagReport { reporter: from, player: from, manifest_id: id, reason: Reason::NotCharacterPath, by_host: true });
                    return vec![Out { to: Some(from), msg: SkinMsg::Refused { manifest_id: id, reason: RefuseReason::BadManifest } }];
                }
                let p = self.players.get_mut(&from).expect("speaks() found it");
                p.uploaded = false;
                p.sourced.clear();
                p.manifest = Some(manifest.clone());
                p.tag = Some(tag);
                vec![Out { to: None, msg: SkinMsg::PlayerSkin { player: from, manifest_id: id, manifest, kind: Some(tag) } }]
            }
            SkinMsg::Uploaded { manifest_id, sourced } => {
                let p = self.players.get_mut(&from).expect("speaks() found it");
                match &p.manifest {
                    Some(m) if m.id() == manifest_id => {
                        // only hashes of the manifest, each once
                        let named = m.blobs();
                        let mut seen = BTreeSet::new();
                        let sourced: Vec<Hash> = sourced.into_iter().filter(|h| named.contains_key(h) && seen.insert(*h)).collect();
                        p.uploaded = true;
                        p.sourced = sourced.clone();
                        vec![Out { to: None, msg: SkinMsg::Uploaded { manifest_id, sourced } }]
                    }
                    _ => Vec::new(),
                }
            }
            SkinMsg::Resend { manifest_id, hashes } => {
                // A viewer can request files from another player only, even when two looks are identical.
                for (&owner, p) in &self.players {
                    if owner == from { continue; }
                    let Some(m) = p.manifest.as_ref().filter(|m| m.id() == manifest_id) else { continue };
                    if hashes.is_empty() || hashes.len() > m.files.len().max(self.lim.max_files) {
                        return Vec::new();
                    }
                    let hashes = m.requested(hashes, &p.sourced);
                    if hashes.is_empty() { return Vec::new(); }
                    return vec![Out { to: Some(owner), msg: SkinMsg::Resend { manifest_id, hashes: hashes.into_iter().collect() } }];
                }
                Vec::new()
            }
            SkinMsg::Flag { player, manifest_id, reason } => {
                // only the appearance the host holds for that player, once per reporter and appearance (a lying reporter can
                // at worst send one player back to the default character; the host sees who reported)
                if self.id_of(player) != Some(manifest_id) || self.reported.contains(&(from, manifest_id)) {
                    return Vec::new();
                }
                self.reported.insert((from, manifest_id));
                if self.flags.len() >= FLAGS_KEPT {
                    self.flags.remove(0);
                }
                self.flags.push(FlagReport { reporter: from, player, manifest_id, reason, by_host: false });
                self.clear(player)
            }
            // host -> client kinds sent by a client: not a client's to send
            SkinMsg::PlayerSkin { .. } | SkinMsg::Cleared { .. } | SkinMsg::Refused { .. } => Vec::new(),
        }
    }

    /// The player went back to the default appearance.
    pub fn clear(&mut self, client: u32) -> Vec<Out> {
        let Some(p) = self.players.get_mut(&client) else { return Vec::new() };
        if p.manifest.take().is_none() {
            return Vec::new();
        }
        p.uploaded = false;
        p.tag = None;
        p.sourced.clear();
        vec![Out { to: None, msg: SkinMsg::Cleared { player: client } }]
    }

    pub fn manifest_of(&self, client: u32) -> Option<&Manifest> {
        self.players.get(&client)?.manifest.as_ref()
    }

    /// The type and version the player announced (what the host shows next to the player).
    pub fn kind_of(&self, client: u32) -> Option<AppearanceKind> {
        self.players.get(&client)?.tag.map(AppearanceKind::from_tag)
    }

    pub fn id_of(&self, client: u32) -> Option<Hash> {
        self.manifest_of(client).map(Manifest::id)
    }
}

/// What a character is drawn with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown<'a, R> {
    /// the default character of the role (while the files are coming, with an old program, after a failure)
    RoleDefault(&'a R),
    Custom(Hash),
}

/// The appearance belongs to the PLAYER, not to the seat: with the default appearance the character follows the role the
/// player sits in; with a custom one it stays the same whatever the role, and is drawn only once every file is in the cache
/// (`custom_ready`), the role's default character showing meanwhile.
pub fn displayed<'a, R>(role: &'a R, custom: Option<Hash>, custom_ready: bool) -> Shown<'a, R> {
    match custom {
        Some(id) if custom_ready => Shown::Custom(id),
        _ => Shown::RoleDefault(role),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{ManifestFile, MANIFEST_VERSION};

    fn m(tag: u8) -> Manifest {
        Manifest { version: MANIFEST_VERSION, description: "{}".into(), files: vec![ManifestFile { path: format!("chara/x/{tag}.mdl"), size: 10, sha256: Hash::of(&[tag]) }] }
    }

    #[test]
    fn announce_is_relayed_to_everybody_and_replayed_to_late_joiners() {
        let mut b = HostBook::new(Limits::default(), true);
        b.join(1, "0.0.1 skin/1");
        b.join(2, "0.0.1 skin/1");
        let out = b.on_message(1, SkinMsg::Announce { manifest: m(1), kind: None });
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].to, None);
        b.on_message(1, SkinMsg::Uploaded { manifest_id: m(1).id(), sourced: Vec::new() });
        let late = b.join(3, "0.0.1 skin/1");
        assert_eq!(late.len(), 2, "the appearance, then the news that it is uploaded");
        assert!(late.iter().all(|o| o.to == Some(3)));
        assert_eq!(b.leave(1), vec![Out { to: None, msg: SkinMsg::Cleared { player: 1 } }]);
    }

    #[test]
    fn an_old_program_gets_nothing_and_its_messages_are_ignored() {
        let mut b = HostBook::new(Limits::default(), true);
        b.join(1, "0.0.1 skin/1");
        b.on_message(1, SkinMsg::Announce { manifest: m(1), kind: None });
        assert!(b.join(2, "0.0.1").is_empty(), "no skin frame for a program that did not announce the capability");
        assert!(!b.may_receive(2));
        assert!(b.on_message(2, SkinMsg::Announce { manifest: m(2), kind: None }).is_empty());
        assert!(b.manifest_of(2).is_none());
    }

    #[test]
    fn bad_announcements_are_refused_with_a_reason() {
        let mut b = HostBook::new(Limits::default(), true);
        b.join(1, "skin/1");
        let mut big = m(1);
        big.files[0].size = u32::MAX;
        let o = b.on_message(1, SkinMsg::Announce { manifest: big.clone(), kind: None });
        assert_eq!(o[0].msg, SkinMsg::Refused { manifest_id: big.id(), reason: RefuseReason::TooBig });
        let mut bad = m(1);
        bad.files[0].path = "../evil.exe".into();
        let o = b.on_message(1, SkinMsg::Announce { manifest: bad.clone(), kind: None });
        assert_eq!(o[0].msg, SkinMsg::Refused { manifest_id: bad.id(), reason: RefuseReason::BadManifest });
        let mut off = HostBook::new(Limits::default(), false);
        off.join(1, "skin/1");
        assert!(matches!(off.on_message(1, SkinMsg::Announce { manifest: m(1), kind: None })[0].msg, SkinMsg::Refused { reason: RefuseReason::Disabled, .. }));
    }

    #[test]
    fn resend_reaches_the_owner_only() {
        let mut b = HostBook::new(Limits::default(), true);
        b.join(1, "skin/1");
        b.join(2, "skin/1");
        b.on_message(1, SkinMsg::Announce { manifest: m(1), kind: None });
        let r = SkinMsg::Resend { manifest_id: m(1).id(), hashes: vec![Hash::of(&[1])] };
        assert!(b.on_message(1, r.clone()).is_empty());
        let mixed = SkinMsg::Resend { manifest_id: m(1).id(), hashes: vec![Hash::of(&[1]), Hash::of(&[1]), Hash::of(&[2])] };
        assert_eq!(b.on_message(2, mixed), vec![Out { to: Some(1), msg: r.clone() }]);
        b.on_message(1, SkinMsg::Uploaded { manifest_id: m(1).id(), sourced: vec![Hash::of(&[1])] });
        assert!(b.on_message(2, r).is_empty());
        assert!(b.on_message(2, SkinMsg::Resend { manifest_id: Hash::of(b"nobody"), hashes: vec![] }).is_empty());
        assert!(b.on_message(2, SkinMsg::Cleared { player: 1 }).is_empty(), "a client cannot clear somebody else");
    }

    #[test]
    fn a_report_sends_the_player_back_to_the_default_character_for_everybody() {
        let mut b = HostBook::new(Limits::default(), true);
        for c in 1..=3 {
            b.join(c, "skin/1");
        }
        b.on_message(1, SkinMsg::Announce { manifest: m(1), kind: None });
        let id = m(1).id();
        let wrong = SkinMsg::Flag { player: 1, manifest_id: Hash::of(b"other"), reason: Reason::HashMismatch };
        assert!(b.on_message(2, wrong).is_empty(), "not the appearance the host holds");
        let f = SkinMsg::Flag { player: 1, manifest_id: id, reason: Reason::ParseFailed };
        assert_eq!(b.on_message(2, f.clone()), vec![Out { to: None, msg: SkinMsg::Cleared { player: 1 } }]);
        assert!(b.manifest_of(1).is_none());
        assert_eq!(b.take_flags(), vec![FlagReport { reporter: 2, player: 1, manifest_id: id, reason: Reason::ParseFailed, by_host: false }]);
        assert!(b.take_flags().is_empty());
        b.on_message(1, SkinMsg::Announce { manifest: m(1), kind: None });
        assert!(b.on_message(2, f).is_empty(), "the same viewer cannot report the same appearance twice");
        assert!(b.on_message(3, SkinMsg::Flag { player: 1, manifest_id: id, reason: Reason::BadMagic }).len() == 1);
    }

    fn skin_m() -> Manifest {
        Manifest { version: MANIFEST_VERSION, description: "{}".into(), files: vec![ManifestFile { path: "Madoka.glb".into(), size: 100, sha256: Hash::of(b"glb") }] }
    }

    #[test]
    fn the_announced_type_is_kept_relayed_replayed_and_checked_against_the_files() {
        let mut b = HostBook::new(Limits::default(), true);
        for c in 1..=2 {
            b.join(c, "skin/1");
        }
        // no type (an old peer): the content's own, and it is relayed with a tag so that viewers need not guess
        let out = b.on_message(1, SkinMsg::Announce { manifest: m(1), kind: None });
        let SkinMsg::PlayerSkin { kind, .. } = &out[0].msg else { panic!("relayed") };
        assert_eq!(kind.map(AppearanceKind::from_tag), Some(AppearanceKind::Game26));
        assert_eq!(b.kind_of(1), Some(AppearanceKind::Game26));
        // 8.0 and converted skins are announced with their type
        let out = b.on_message(2, SkinMsg::Announce { manifest: skin_m(), kind: Some(AppearanceKind::ConvertedSkin { format: 1 }.tag()) });
        assert!(matches!(&out[0].msg, SkinMsg::PlayerSkin { kind: Some(t), .. } if AppearanceKind::from_tag(*t) == AppearanceKind::ConvertedSkin { format: 1 }));
        b.on_message(1, SkinMsg::Announce { manifest: m(1), kind: Some(AppearanceKind::Game80.tag()) });
        assert_eq!(b.kind_of(1), Some(AppearanceKind::Game80));
        // the host replays the type to a late joiner
        let late = b.join(3, "skin/1");
        let kinds: Vec<_> = late.iter().filter_map(|o| if let SkinMsg::PlayerSkin { player, kind, .. } = &o.msg { Some((*player, kind.map(AppearanceKind::from_tag))) } else { None }).collect();
        assert_eq!(kinds, vec![(1, Some(AppearanceKind::Game80)), (2, Some(AppearanceKind::ConvertedSkin { format: 1 }))]);
        // an appearance announced with a converted skin's files, and the reverse: refused, and the host sees it
        let o = b.on_message(1, SkinMsg::Announce { manifest: skin_m(), kind: Some(AppearanceKind::Game80.tag()) });
        assert!(matches!(o[0].msg, SkinMsg::Refused { reason: RefuseReason::BadManifest, .. }));
        let o = b.on_message(2, SkinMsg::Announce { manifest: m(2), kind: Some(AppearanceKind::ConvertedSkin { format: 1 }.tag()) });
        assert!(matches!(o[0].msg, SkinMsg::Refused { reason: RefuseReason::BadManifest, .. }));
        let f = b.take_flags();
        assert_eq!(f.len(), 2);
        assert!(f.iter().all(|x| x.by_host && x.reason == Reason::NotCharacterPath));
        assert_eq!(b.kind_of(1), Some(AppearanceKind::Game80), "the refused announcement changed nothing");
        // a type of a newer program: kept and relayed as it came, nobody fails
        let future = KindTag { kind: 9, format: 0, schema: 1 };
        let o = b.on_message(1, SkinMsg::Announce { manifest: m(3), kind: Some(future) });
        assert!(matches!(&o[0].msg, SkinMsg::PlayerSkin { kind: Some(t), .. } if *t == future));
        assert_eq!(b.kind_of(1), Some(AppearanceKind::Unknown(9)));
        // the files the owner does not send: only hashes of the manifest, replayed after Uploaded
        let id = m(3).id();
        let extra = Hash::of(b"not in the manifest");
        let o = b.on_message(1, SkinMsg::Uploaded { manifest_id: id, sourced: vec![Hash::of(&[3]), extra, Hash::of(&[3])] });
        assert_eq!(o[0].msg, SkinMsg::Uploaded { manifest_id: id, sourced: vec![Hash::of(&[3])] });
        let late = b.join(4, "skin/1");
        assert!(late.iter().any(|o| o.msg == SkinMsg::Uploaded { manifest_id: id, sourced: vec![Hash::of(&[3])] }));
    }

    #[test]
    fn the_appearance_follows_the_player_not_the_seat() {
        let id = Hash::of(b"me");
        assert_eq!(displayed(&"T1", None, false), Shown::RoleDefault(&"T1"));
        assert_eq!(displayed(&"H1", None, false), Shown::RoleDefault(&"H1"), "default appearance: follows the role");
        assert_eq!(displayed(&"T1", Some(id), true), Shown::Custom(id));
        assert_eq!(displayed(&"H1", Some(id), true), Shown::Custom(id), "custom appearance: kept when the role changes");
        assert_eq!(displayed(&"H1", Some(id), false), Shown::RoleDefault(&"H1"), "files not all there: the role's default character meanwhile");
    }
}
