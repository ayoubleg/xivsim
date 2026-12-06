//! What a session says about itself to somebody who only has its code ("what is this session?", before joining).
//!
//! The host builds a [`SessionInfo`] (ids and versions only, never text: the screen translates them) and pushes it to
//! the relay as one JSON text frame whenever it changes; the relay keeps the last one and serves it on
//! `GET /sessions/{code}` next to a peer count. Nothing in it goes beyond what a guest sees once it is in: nicknames,
//! seats, roles, the fight. No address, no ping, no token. The relay never reads it beyond its size and "is a JSON
//! object" (docs/tech/multiplayer.md, "Session info").

use serde::{Deserialize, Serialize};
use xivsim_sim_core::{RunMode, Slot};

use crate::msg::{PackVersion, RunRequest, SessionPhase, PROTOCOL_VERSION};

/// Layout version of [`SessionInfo`] (a client that does not know it says "version of the program").
pub const INFO_SCHEMA: u32 = 1;
/// The relay keeps at most this many bytes of serialised info (16 peers of 20 characters fit in a quarter of it).
pub const INFO_MAX_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersonRole {
    Host,
    Admin,
    Guest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatKind {
    Empty,
    Bot,
    Human,
}

/// A connected person (the host included).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonInfo {
    pub nick: String,
    pub role: PersonRole,
    /// None = spectator
    pub seat: Option<Slot>,
}

/// The fight in progress (or announced), as ids of the pack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FightInfo {
    /// `mechanic`, `phase` or `full`
    pub kind: String,
    pub phase: Option<String>,
    pub mechanic: Option<String>,
    pub start: Option<String>,
    pub strat: String,
}

impl FightInfo {
    pub fn of(req: &RunRequest) -> FightInfo {
        let (kind, phase, mechanic, start) = match &req.mode {
            RunMode::Mechanic { phase, mechanic } => ("mechanic", Some(phase.clone()), Some(mechanic.clone()), None),
            RunMode::Phase { phase, start } => ("phase", Some(phase.clone()), None, Some(start.clone())),
            RunMode::FullPull => ("full", None, None, req.begin.as_ref().map(|b| b.0.clone())),
        };
        FightInfo { kind: kind.into(), phase, mechanic, start, strat: req.strat.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub schema: u32,
    /// session protocol (`PROTOCOL_VERSION`) of the host
    pub protocol: u16,
    pub app_version: String,
    /// people the host lets in (itself included)
    pub max_clients: u8,
    /// the pack of the fight, with the version its host declares
    pub pack: Option<PackVersion>,
    /// the shared base pack (`common`) the pack runs on
    pub base: Option<PackVersion>,
    pub fight: Option<FightInfo>,
    pub state: SessionPhase,
    /// new guests are refused
    pub locked: bool,
    pub people: Vec<PersonInfo>,
    /// the eight seats in `Slot::ALL` order
    pub seats: Vec<SeatKind>,
}

impl SessionInfo {
    /// Slots a newcomer may take (nobody sits there): empty or on a bot.
    pub fn takable(&self) -> Vec<Slot> {
        Slot::ALL.into_iter().filter(|s| self.seats.get(s.index()).copied().unwrap_or(SeatKind::Human) != SeatKind::Human).collect()
    }

    /// Who sits in `slot`, if a person does.
    pub fn sitter(&self, slot: Slot) -> Option<&PersonInfo> {
        self.people.iter().find(|p| p.seat == Some(slot))
    }

    /// Compact JSON; `None` when it would not fit the relay's cap (never with 16 people).
    pub fn to_json(&self) -> Option<String> {
        let s = serde_json::to_string(self).ok()?;
        (s.len() <= INFO_MAX_BYTES).then_some(s)
    }

    pub fn from_json(s: &str) -> Option<SessionInfo> {
        let i: SessionInfo = serde_json::from_str(s).ok()?;
        (i.schema == INFO_SCHEMA).then_some(i)
    }

    /// True when a host of this program version and a program of ours speak the same session protocol.
    pub fn same_protocol(&self) -> bool {
        self.protocol == PROTOCOL_VERSION
    }
}

/// The relay's answer to `GET /sessions/{code}`: `{"code":..,"v":1,"peers":N,"info":{..}|null}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayAnswer {
    /// peers connected to the relay session (the host included)
    pub peers: u32,
    /// None: the host has not published yet (just created), or published a layout this program does not know
    pub info: Option<SessionInfo>,
    /// `info` was present but of another layout: the host runs another version of the program
    pub unknown_layout: bool,
}

impl RelayAnswer {
    pub fn parse(body: &str) -> Option<RelayAnswer> {
        let v: serde_json::Value = serde_json::from_str(body).ok()?;
        let peers = v.get("peers").and_then(|p| p.as_u64()).unwrap_or(0) as u32;
        let raw = v.get("info").filter(|i| i.is_object());
        let info = raw.and_then(|i| SessionInfo::from_json(&i.to_string()));
        Some(RelayAnswer { peers, unknown_layout: raw.is_some() && info.is_none(), info })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SessionInfo {
        SessionInfo {
            schema: INFO_SCHEMA,
            protocol: PROTOCOL_VERSION,
            app_version: "0.0.0".into(),
            max_clients: 8,
            pack: Some(PackVersion { id: "tea".into(), version: "1.2".into() }),
            base: Some(PackVersion { id: "common".into(), version: "1.0".into() }),
            fight: Some(FightInfo { kind: "mechanic".into(), phase: Some("p1".into()), mechanic: Some("protean_1".into()), start: None, strat: "lpdu".into() }),
            state: SessionPhase::Paused,
            locked: false,
            people: vec![
                PersonInfo { nick: "Hoster".into(), role: PersonRole::Host, seat: Some(Slot::R1) },
                PersonInfo { nick: "Watcher".into(), role: PersonRole::Guest, seat: None },
            ],
            seats: vec![SeatKind::Bot, SeatKind::Bot, SeatKind::Bot, SeatKind::Bot, SeatKind::Bot, SeatKind::Bot, SeatKind::Human, SeatKind::Empty],
        }
    }

    #[test]
    fn json_round_trip_and_free_seats() {
        let i = sample();
        let j = i.to_json().unwrap();
        assert!(j.len() < INFO_MAX_BYTES / 4);
        assert_eq!(SessionInfo::from_json(&j), Some(i.clone()));
        let t = i.takable();
        assert_eq!(t.len(), 7);
        assert!(!t.contains(&Slot::R1) && t.contains(&Slot::R2));
        assert_eq!(i.sitter(Slot::R1).map(|p| p.nick.as_str()), Some("Hoster"));
    }

    #[test]
    fn relay_answer_cases() {
        let j = sample().to_json().unwrap();
        let a = RelayAnswer::parse(&format!("{{\"code\":\"ABCDEFGH\",\"v\":1,\"peers\":2,\"info\":{j}}}")).unwrap();
        assert_eq!(a.peers, 2);
        assert!(a.info.is_some() && !a.unknown_layout);
        let none = RelayAnswer::parse("{\"code\":\"ABCDEFGH\",\"v\":1,\"peers\":1,\"info\":null}").unwrap();
        assert!(none.info.is_none() && !none.unknown_layout);
        let other = RelayAnswer::parse("{\"peers\":1,\"info\":{\"schema\":99}}").unwrap();
        assert!(other.info.is_none() && other.unknown_layout);
        assert!(RelayAnswer::parse("not json").is_none());
    }
}
