//! Transports (04 §2): the session only sees frames of bytes between peers. Phase 1 ships the in-memory transport
//! (solo, tests) and a test wrapper that injects latency and losses; network transports come later behind the same
//! trait. Nothing here uses threads or the system clock (wasm32 tab = one thread; time is passed in).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

/// 0 = host.
pub type PeerId = u32;

/// Peer id of the host on every transport.
pub const HOST_PEER: PeerId = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// Ordered, nothing lost.
    Reliable,
    /// May drop / reorder; never used in phase 1.
    Unreliable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransportEvent {
    Connected(PeerId),
    Disconnected(PeerId),
    Message { from: PeerId, channel: Channel, bytes: Vec<u8> },
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    #[error("peer {0} is not connected")]
    NotConnected(PeerId),
}

pub trait Transport {
    fn local_id(&self) -> PeerId;
    fn send(&mut self, to: PeerId, channel: Channel, bytes: Vec<u8>) -> Result<(), TransportError>;
    /// Host side: to every connected peer.
    fn broadcast(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), TransportError>;
    fn poll(&mut self, out: &mut Vec<TransportEvent>);
    fn close(&mut self, peer: PeerId);
    /// Drop `peer` and keep it from coming back through this transport (a kick; the relay remembers the address).
    fn ban(&mut self, peer: PeerId) {
        self.close(peer);
    }
    /// Why this transport ended, when the carrier said so: `host_left` (the relay announced the end of the session),
    /// or the relay's own close reason (`rate_limited`, `idle`, `frame_too_big`). None while it is up or when the link
    /// just dropped.
    fn close_reason(&self) -> Option<String> {
        None
    }
}

/// Which kind of peers a transport carries. `Local` = the host application's own UI (and solo): its client has the
/// host rights. `Remote` = everybody else (WebRTC, TCP/WebSocket, simulated hub clients).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportRole {
    Local,
    Remote,
}

// ---------------------------------------------------------------------------------------------------------------------
// In-memory transport
// ---------------------------------------------------------------------------------------------------------------------

type Packet = (Channel, Vec<u8>);

#[derive(Default)]
struct Link {
    /// client -> host
    up: VecDeque<Packet>,
    /// host -> client
    down: VecDeque<Packet>,
    host_connect_pending: bool,
    client_connect_pending: bool,
    closed_by_host: bool,
    closed_by_client: bool,
    host_saw_close: bool,
    client_saw_close: bool,
}

impl Link {
    fn open(&self) -> bool {
        !self.closed_by_host && !self.closed_by_client
    }
}

#[derive(Default)]
struct Hub {
    next_peer: PeerId,
    links: BTreeMap<PeerId, Link>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Host,
    Client(PeerId),
}

/// Two in-process endpoints (or one host and n clients) sharing queues. Messages are bytes, exactly as on a network,
/// so the solo path exercises the network path (04 §1).
pub struct MemoryTransport {
    hub: Rc<RefCell<Hub>>,
    side: Side,
}

impl MemoryTransport {
    /// Host end + one client end.
    pub fn pair() -> (MemoryTransport, MemoryTransport) {
        let (host, mut clients) = MemoryTransport::hub(1);
        (host, clients.remove(0))
    }

    /// Host end + `n` simulated clients (peer ids 1..=n).
    pub fn hub(n: usize) -> (MemoryTransport, Vec<MemoryTransport>) {
        let hub = Rc::new(RefCell::new(Hub { next_peer: 1, links: BTreeMap::new() }));
        let host = MemoryTransport { hub, side: Side::Host };
        let clients = (0..n).map(|_| host.connect_client()).collect();
        (host, clients)
    }

    /// A new client end connected to the host end of this hub (late joiner, reconnection). Callable on any end.
    pub fn connect_client(&self) -> MemoryTransport {
        let mut h = self.hub.borrow_mut();
        let id = h.next_peer;
        h.next_peer += 1;
        h.links.insert(id, Link { host_connect_pending: true, client_connect_pending: true, ..Link::default() });
        MemoryTransport { hub: self.hub.clone(), side: Side::Client(id) }
    }
}

impl Transport for MemoryTransport {
    fn local_id(&self) -> PeerId {
        match self.side {
            Side::Host => HOST_PEER,
            Side::Client(id) => id,
        }
    }

    fn send(&mut self, to: PeerId, channel: Channel, bytes: Vec<u8>) -> Result<(), TransportError> {
        let mut h = self.hub.borrow_mut();
        match self.side {
            Side::Host => match h.links.get_mut(&to) {
                Some(l) if l.open() => {
                    l.down.push_back((channel, bytes));
                    Ok(())
                }
                _ => Err(TransportError::NotConnected(to)),
            },
            Side::Client(me) => {
                if to != HOST_PEER {
                    return Err(TransportError::NotConnected(to));
                }
                match h.links.get_mut(&me) {
                    Some(l) if l.open() => {
                        l.up.push_back((channel, bytes));
                        Ok(())
                    }
                    _ => Err(TransportError::NotConnected(to)),
                }
            }
        }
    }

    fn broadcast(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), TransportError> {
        let peers: Vec<PeerId> = match self.side {
            Side::Host => self.hub.borrow().links.iter().filter(|(_, l)| l.open()).map(|(k, _)| *k).collect(),
            Side::Client(_) => vec![HOST_PEER],
        };
        for p in peers {
            self.send(p, channel, bytes.to_vec())?;
        }
        Ok(())
    }

    fn poll(&mut self, out: &mut Vec<TransportEvent>) {
        let mut h = self.hub.borrow_mut();
        match self.side {
            Side::Host => {
                for (id, l) in h.links.iter_mut() {
                    if l.host_connect_pending {
                        l.host_connect_pending = false;
                        out.push(TransportEvent::Connected(*id));
                    }
                    if !l.closed_by_host {
                        while let Some((channel, bytes)) = l.up.pop_front() {
                            out.push(TransportEvent::Message { from: *id, channel, bytes });
                        }
                    }
                    if l.closed_by_client && !l.host_saw_close {
                        l.host_saw_close = true;
                        out.push(TransportEvent::Disconnected(*id));
                    }
                }
            }
            Side::Client(me) => {
                let Some(l) = h.links.get_mut(&me) else { return };
                if l.client_connect_pending {
                    l.client_connect_pending = false;
                    out.push(TransportEvent::Connected(HOST_PEER));
                }
                if !l.closed_by_client {
                    while let Some((channel, bytes)) = l.down.pop_front() {
                        out.push(TransportEvent::Message { from: HOST_PEER, channel, bytes });
                    }
                }
                if l.closed_by_host && !l.client_saw_close {
                    l.client_saw_close = true;
                    out.push(TransportEvent::Disconnected(HOST_PEER));
                }
            }
        }
    }

    fn close(&mut self, peer: PeerId) {
        let mut h = self.hub.borrow_mut();
        match self.side {
            Side::Host => {
                if let Some(l) = h.links.get_mut(&peer) {
                    l.closed_by_host = true;
                    l.host_saw_close = true;
                }
            }
            Side::Client(me) => {
                if let Some(l) = h.links.get_mut(&me) {
                    l.closed_by_client = true;
                    l.client_saw_close = true;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Latency / loss injection (tests)
// ---------------------------------------------------------------------------------------------------------------------

/// Time source shared by the test wrappers of one simulated network (seconds, set by the test loop).
#[derive(Clone, Debug, Default)]
pub struct LinkClock(Rc<Cell<f64>>);

impl LinkClock {
    pub fn new() -> LinkClock {
        LinkClock::default()
    }
    pub fn set(&self, now_s: f64) {
        self.0.set(now_s);
    }
    pub fn now(&self) -> f64 {
        self.0.get()
    }
}

/// Conditions of one direction of a link (the wrapper delays what its endpoint SENDS).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkConditions {
    /// one-way delay, s
    pub latency_s: f64,
    /// extra delay drawn uniformly in [0, jitter_s)
    pub jitter_s: f64,
    /// probability that one transmission is lost (0..1)
    pub loss: f64,
    /// retransmission delay of a lost reliable frame, s (stands for the SCTP / TCP retransmission timer)
    pub rto_s: f64,
    pub seed: u64,
}

impl Default for LinkConditions {
    fn default() -> LinkConditions {
        LinkConditions { latency_s: 0.05, jitter_s: 0.02, loss: 0.1, rto_s: 0.1, seed: 1 }
    }
}

/// Counters of a [`LossyTransport`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkStats {
    pub sent: u64,
    pub delivered: u64,
    /// reliable frames that needed at least one retransmission
    pub retransmitted: u64,
    /// unreliable frames dropped
    pub dropped: u64,
}

struct Delayed {
    at: f64,
    order: u64,
    to: PeerId,
    channel: Channel,
    bytes: Vec<u8>,
}

/// Wraps any transport and delays (and, on the unreliable channel, drops / reorders) what it sends. The reliable
/// channel keeps its contract: a lost transmission is retransmitted after `rto_s` and later frames wait behind it
/// (head-of-line blocking), so nothing is lost and the order is kept. Wrap both ends for a two-way link.
pub struct LossyTransport {
    inner: Box<dyn Transport>,
    clock: LinkClock,
    cond: LinkConditions,
    rng: u64,
    order: u64,
    queue: Vec<Delayed>,
    last_reliable: BTreeMap<PeerId, f64>,
    peers: BTreeSet<PeerId>,
    pub stats: LinkStats,
}

impl LossyTransport {
    pub fn new(inner: Box<dyn Transport>, clock: LinkClock, cond: LinkConditions) -> LossyTransport {
        LossyTransport {
            inner,
            clock,
            cond,
            rng: cond.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            order: 0,
            queue: Vec::new(),
            last_reliable: BTreeMap::new(),
            peers: BTreeSet::new(),
            stats: LinkStats::default(),
        }
    }

    /// Uniform in [0, 1) (xorshift64*: test-only randomness, seeded).
    fn rand(&mut self) -> f64 {
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn flush(&mut self) {
        let now = self.clock.now();
        if self.queue.iter().all(|d| d.at > now) {
            return;
        }
        self.queue.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.order.cmp(&b.order)));
        let split = self.queue.partition_point(|d| d.at <= now);
        let due: Vec<Delayed> = self.queue.drain(..split).collect();
        for d in due {
            if self.inner.send(d.to, d.channel, d.bytes).is_ok() {
                self.stats.delivered += 1;
            }
        }
    }

    /// Frames still in flight.
    pub fn in_flight(&self) -> usize {
        self.queue.len()
    }
}

impl Transport for LossyTransport {
    fn local_id(&self) -> PeerId {
        self.inner.local_id()
    }

    fn send(&mut self, to: PeerId, channel: Channel, bytes: Vec<u8>) -> Result<(), TransportError> {
        self.stats.sent += 1;
        let now = self.clock.now();
        let mut at = now + self.cond.latency_s + self.cond.jitter_s * self.rand();
        match channel {
            Channel::Reliable => {
                let mut lost = false;
                while self.rand() < self.cond.loss {
                    at += self.cond.rto_s;
                    lost = true;
                }
                if lost {
                    self.stats.retransmitted += 1;
                }
                let last = self.last_reliable.entry(to).or_insert(f64::NEG_INFINITY);
                if at < *last {
                    at = *last;
                }
                *last = at;
            }
            Channel::Unreliable => {
                if self.rand() < self.cond.loss {
                    self.stats.dropped += 1;
                    return Ok(());
                }
            }
        }
        self.order += 1;
        self.queue.push(Delayed { at, order: self.order, to, channel, bytes });
        self.flush();
        Ok(())
    }

    fn broadcast(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), TransportError> {
        let peers: Vec<PeerId> = self.peers.iter().copied().collect();
        for p in peers {
            self.send(p, channel, bytes.to_vec())?;
        }
        Ok(())
    }

    fn poll(&mut self, out: &mut Vec<TransportEvent>) {
        self.flush();
        let start = out.len();
        self.inner.poll(out);
        for e in &out[start..] {
            match e {
                TransportEvent::Connected(p) => {
                    self.peers.insert(*p);
                }
                TransportEvent::Disconnected(p) => {
                    self.peers.remove(p);
                }
                TransportEvent::Message { .. } => {}
            }
        }
    }

    fn close(&mut self, peer: PeerId) {
        // Graceful close (see the tests below): what is still in flight towards that peer is delivered first (a `Kicked` before the close).
        self.queue.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.order.cmp(&b.order)));
        let (to_peer, rest): (Vec<Delayed>, Vec<Delayed>) = std::mem::take(&mut self.queue).into_iter().partition(|d| d.to == peer);
        self.queue = rest;
        for d in to_peer {
            if self.inner.send(d.to, d.channel, d.bytes).is_ok() {
                self.stats.delivered += 1;
            }
        }
        self.inner.close(peer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn received(t: &mut dyn Transport) -> Vec<(Channel, Vec<u8>)> {
        let mut ev = Vec::new();
        t.poll(&mut ev);
        ev.into_iter()
            .filter_map(|e| match e {
                TransportEvent::Message { channel, bytes, .. } => Some((channel, bytes)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn memory_pair_connects_delivers_and_closes() {
        let (mut h, mut c) = MemoryTransport::pair();
        let mut ev = Vec::new();
        h.poll(&mut ev);
        assert_eq!(ev, vec![TransportEvent::Connected(1)]);
        ev.clear();
        c.poll(&mut ev);
        assert_eq!(ev, vec![TransportEvent::Connected(HOST_PEER)]);
        c.send(HOST_PEER, Channel::Reliable, vec![1, 2]).unwrap();
        h.send(1, Channel::Reliable, vec![3]).unwrap();
        assert_eq!(received(&mut h), vec![(Channel::Reliable, vec![1, 2])]);
        h.close(1);
        let mut ev = Vec::new();
        c.poll(&mut ev);
        assert_eq!(
            ev,
            vec![
                TransportEvent::Message { from: HOST_PEER, channel: Channel::Reliable, bytes: vec![3] },
                TransportEvent::Disconnected(HOST_PEER)
            ]
        );
        assert_eq!(c.send(HOST_PEER, Channel::Reliable, vec![9]), Err(TransportError::NotConnected(HOST_PEER)));
    }

    #[test]
    fn lossy_reliable_keeps_everything_in_order_unreliable_drops() {
        let clock = LinkClock::new();
        let (h, mut c) = MemoryTransport::pair();
        let cond = LinkConditions { latency_s: 0.05, jitter_s: 0.05, loss: 0.3, rto_s: 0.1, seed: 3 };
        let mut h = LossyTransport::new(Box::new(h), clock.clone(), cond);
        let mut ev = Vec::new();
        h.poll(&mut ev);
        c.poll(&mut ev);
        let mut got = Vec::new();
        let mut first_arrival = None;
        for i in 0..1000u32 {
            clock.set(i as f64 / 60.0);
            h.send(1, Channel::Reliable, i.to_le_bytes().to_vec()).unwrap();
            h.send(1, Channel::Unreliable, vec![0xEE]).unwrap();
            h.poll(&mut Vec::new());
            for (ch, b) in received(&mut c) {
                if ch == Channel::Reliable {
                    first_arrival.get_or_insert(i);
                    got.push(u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                }
            }
        }
        for k in 0..600 {
            clock.set(1000.0 / 60.0 + k as f64 / 60.0);
            h.poll(&mut Vec::new());
            got.extend(received(&mut c).into_iter().filter(|(ch, _)| *ch == Channel::Reliable).map(|(_, b)| {
                u32::from_le_bytes([b[0], b[1], b[2], b[3]])
            }));
        }
        assert_eq!(got, (0..1000).collect::<Vec<u32>>());
        assert!(first_arrival.unwrap() >= 3, "latency applied");
        assert!(h.stats.retransmitted > 100);
        assert!(h.stats.dropped > 100 && h.stats.dropped < 600, "{:?}", h.stats);
    }
}
