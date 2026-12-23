//! `session`: host-authoritative session on top of sim-core (docs/design/04-session-protocol.md).
//!
//! The host alone owns the `Sim` and its scripts; clients send intentions and receive state and events. Solo is a
//! host plus one local client over [`MemoryTransport::pair`]: the same code and messages as a network session.
//! Everything is driven by `poll(now_s)` with time passed in: no thread, no system clock (wasm32-compatible).

pub mod client;
pub mod delta;
pub mod host;
pub mod info;
pub mod library;
pub mod msg;
pub mod nick;
/// Run factory over a mounted pack and the Rhai host, shared by the cli and the app (feature `packs`).
#[cfg(feature = "packs")]
pub mod pack_run;
pub mod record;
pub mod signs;
pub mod transport;
/// Relay address helpers shared by both WebSocket transports.
#[cfg(feature = "ws")]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod relay_url;
/// WebSocket transport through the session relay (feature `ws`): sockets and threads-free polling natively.
#[cfg(all(feature = "ws", not(target_arch = "wasm32")))]
pub mod ws;
/// Same module for the browser (feature `ws`, wasm32): the page's own WebSocket and `fetch`, connection is `async`.
#[cfg(all(feature = "ws", target_arch = "wasm32"))]
#[path = "ws_web.rs"]
pub mod ws;

pub use client::{Client, ClientConfig, ClientHello, ClientStatus, InterpolatedView, LocalMotion};
pub use delta::ViewDelta;
pub use host::{solo, Host, HostConfig, HostError, RunSummary};
pub use info::{FightInfo, PersonInfo, PersonRole, RelayAnswer, SeatKind, SessionInfo, INFO_MAX_BYTES, INFO_SCHEMA};
pub use library::{BuiltRun, PackLibrary, RunFactory, COMMON_PACK};
pub use msg::{
    ClientId, ClientInfo, ClientMsg, FightChange, HostCtl, HostMsg, LobbyState, PackVersion, ProtocolError,
    RejectReason, RunRequest, Seat, SeatPolicy, SessionPhase, TimeState, FIGHT_LOAD_TIMEOUT_S, PROTOCOL_VERSION,
};
pub use nick::{dedupe_nickname, validate_nickname};
pub use record::{JournalRecorder, JournalSpec};
pub use transport::{
    Channel, LinkClock, LinkConditions, LinkStats, LossyTransport, MemoryTransport, PeerId, Transport, TransportError,
    TransportEvent, TransportRole, HOST_PEER,
};
