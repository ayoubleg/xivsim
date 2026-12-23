//! The server's level orders (MapEffect packets, docs/tech/decor-re/replay-orders.md) as the pack gives them.
//!
//! - `game/index.toml` `[territory."<id>"] managed_sg = { 1 = <instance id>, ... }`: order index -> instance id of the shared
//!   group it drives (the territory's `ContentDirectorManagedSG` row).
//! - `phases/<phase>/decor.toml`: `[[order]] at, nth, after, index, state, flag`. `at` is the `call` of an entry of that phase's
//!   timeline (the `nth` one, 0 by default) or `"start"` (phase tick 0); `after` = seconds from that anchor (optional, may be
//!   negative). `index`, `state`, `flag` are the packet's raw values. Instead of `index`, `layout = <LayoutId>` or
//!   `layouts = [<LayoutId>, ...]` addresses placed groups of the territory's `bg.lgb` directly (event objects the server
//!   drives by LayoutId; one order per id).
//!
//! The engine knows no fight: an order fires when the phase reaches its tick; `ArenaState` replays every earlier order as an
//! immediate pose when a shown tree is built (a run that starts at a later phase or start point).

use std::collections::BTreeMap;

use xivsim_pack::Pack;
use xivsim_sim_core::RunDefs;

/// Who a packet addresses: a `ContentDirectorManagedSG` slot (`index`, resolved by `managed_sg`), or an event object bound to
/// a placed group by its LayoutId (`layout` = instance id of the group in the territory's `bg.lgb`; the server addresses the
/// P4 clocks of TEA that way, p4-clocks.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    Index(u8),
    Layout(u32),
}

/// One packet: `target` picks the shared group, `flag` is the mask of the timeline slots that run (bit k = timeline k of the
/// group's `.sgb`, inferred); `state` is kept raw, the client's handler only stores it (mapeffect-index.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapOrder {
    pub target: Target,
    pub state: u16,
    pub flag: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheduled {
    /// phase index (0-based)
    pub phase: u8,
    /// phase tick at which the order fires; negative = before the phase began (the replay sent it earlier), it is due from the
    /// phase's first tick and its timeline is then already under way
    pub tick: i64,
    pub order: MapOrder,
}

/// `[[hidden_until]]` of a `decor.toml`: the placed groups `targets` (LayoutIds) are absent from the level at load and appear
/// at the first order addressed to them whose flag mask has a bit of `flag` set. For an object the game's files give no
/// visibility timeline for, but that the pack's author knows is not there at the start (the source is in the pack's comment).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HiddenUntil {
    pub targets: Vec<u32>,
    pub flag: u16,
}

/// `[start_decor]` of a `decor.toml`: the phase begins in the level of another phase (`from`, a phase id) and changes to its
/// own when it reaches tick `until` (R28: TEA's Limit Cut is played in P1's room; the room becomes P2's at the J Kick).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartDecor {
    pub from: String,
    pub until: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Orders {
    /// by phase index: the level the phase begins in when it is not its own
    pub start_decor: BTreeMap<u8, StartDecor>,
    /// Ordered room changes by simulation phase. Recomputed from the clock on a direct start or a seek.
    pub rooms: BTreeMap<u8, BTreeMap<i64, String>>,
    /// groups hidden until an order reaches them
    pub hidden_until: Vec<HiddenUntil>,
    /// order index -> shared-group instance id
    pub managed: BTreeMap<u8, u32>,
    /// sorted by (phase, tick), file order kept between equal ticks
    pub list: Vec<Scheduled>,
}

impl Orders {
    /// How many orders have fired when phase `phase` is at `tick`.
    pub fn due(&self, phase: u8, tick: u64) -> usize {
        self.list.partition_point(|s| (s.phase, s.tick) <= (phase, i64::try_from(tick).unwrap_or(i64::MAX)))
    }

    /// The last explicit room cue holds through the end of the phase. Before it,
    /// fall back to the opening room or the phase's own level. Orders keep the sim's phase.
    pub fn decor_phase(&self, phase: u8, tick: u64) -> Option<&str> {
        let tick = i64::try_from(tick).unwrap_or(i64::MAX);
        if let Some((_, id)) = self.rooms.get(&phase).and_then(|r| r.range(..=tick).next_back()) {
            return Some(id.as_str());
        }
        let s = self.start_decor.get(&phase)?;
        (tick < s.until).then_some(s.from.as_str())
    }

    pub fn upcoming_room(&self, phase: u8, tick: u64) -> Option<&str> {
        let next = i64::try_from(tick).ok()?.checked_add(1)?;
        self.rooms.get(&phase)?.range(next..).next().map(|(_, id)| id.as_str())
    }

    /// The pack's orders with the ones the scripts sent at run time (`WorldView::map_orders`, `map_order(...)`) merged in
    /// by (phase, tick); at equal ticks the pack's own come first. The records are the run's own, so a seek back or a
    /// retry that no longer holds them drops them (`Synced::Rewound` of the animation).
    pub fn with_runtime(&self, recs: &[xivsim_sim_core::MapOrderRec]) -> Orders {
        let mut out = self.clone();
        out.list.extend(recs.iter().map(|r| Scheduled {
            phase: r.phase,
            tick: i64::try_from(r.tick).unwrap_or(i64::MAX),
            order: MapOrder { target: Target::Index(r.index), state: r.state, flag: r.flag },
        }));
        out.list.sort_by_key(|s| (s.phase, s.tick)); // stable
        out
    }

    /// The instance a packet index drives.
    pub fn instance(&self, index: u8) -> Option<u32> {
        self.managed.get(&index).copied()
    }

    /// The instance an order's target drives.
    pub fn resolve(&self, t: Target) -> Option<u32> {
        match t {
            Target::Index(i) => self.instance(i),
            Target::Layout(id) => Some(id),
        }
    }

    /// Every instance the orders drive (managed groups and layout targets).
    pub fn driven(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.managed.values().copied().chain(self.list.iter().filter_map(|s| if let Target::Layout(id) = s.order.target { Some(id) } else { None })).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// From the merged `game/index.toml` and the pack's `phases/<id>/decor.toml` files. Problems are returned as text
    /// (logged by the caller); what parses is kept.
    pub fn build(index: &toml::Table, territory: &str, pack: &Pack, defs: &RunDefs) -> (Orders, Vec<String>) {
        let mut out = Orders { managed: parse_managed(index, territory), ..Orders::default() };
        let mut problems = Vec::new();
        for ph in &defs.phases {
            let Some(f) = pack.file(&format!("phases/{}/decor.toml", ph.id)) else { continue };
            let entries: Vec<(String, u64)> = ph.entries.iter().map(|e| (e.call.clone(), e.fire_tick)).collect();
            let Ok(t) = std::str::from_utf8(&f.bytes) else {
                problems.push(format!("phases/{}/decor.toml: invalid UTF-8", ph.id));
                continue;
            };
            match parse_rooms(&entries, t, |id| defs.phases.iter().any(|p| p.id == id)) {
                Ok(rooms) if !rooms.is_empty() => {
                    out.rooms.insert(ph.index, rooms);
                }
                Ok(_) => {}
                Err(e) => problems.push(format!("phases/{}/decor.toml: {e}", ph.id)),
            }
            match parse_phase(ph.index, &entries, t).and_then(|v| Ok((v, parse_hidden_until(t)?, parse_start_decor(&entries, t)?))) {
                Ok((v, h, s)) => {
                    out.list.extend(v);
                    out.hidden_until.extend(h);
                    match s {
                        Some(s) if !defs.phases.iter().any(|p| p.id == s.from) => problems.push(format!("phases/{}/decor.toml: start_decor: no phase {:?}", ph.id, s.from)),
                        Some(s) => {
                            out.start_decor.insert(ph.index, s);
                        }
                        None => {}
                    }
                }
                Err(e) => problems.push(format!("phases/{}/decor.toml: {e}", ph.id)),
            }
        }
        out.list.sort_by_key(|s| (s.phase, s.tick));
        (out, problems)
    }
}

/// The sky a phase borrows from another one under `Decor::ArenaOnly` (`[arena_only_sky]` of the phase's `decor.toml`):
/// the level effects of the shared group `target` of phase `from`, in the state the order `flag` leaves them in once its
/// timelines have played (a steady state: no transition is played). Only this group's effects are borrowed, none of
/// `from`'s models.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkySpec {
    pub from: String,
    pub target: Target,
    pub flag: u16,
}

/// `[arena_only_sky]` of one `decor.toml`: `phase = "<phase id>"`, `index` (managed slot) or `layout` (LayoutId) of the
/// group, `flag` (mask of the timeline slots that give the steady state). `Ok(None)` without the table.
pub fn parse_sky(text: &str) -> Result<Option<SkySpec>, String> {
    let root: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let Some(t) = root.get("arena_only_sky").and_then(|t| t.as_table()) else { return Ok(None) };
    let from = t.get("phase").and_then(|v| v.as_str()).ok_or("arena_only_sky: no `phase`")?.to_string();
    let int = |k: &str| t.get(k).and_then(|v| v.as_integer());
    let target = match (int("index"), int("layout")) {
        (Some(i), None) => Target::Index(u8::try_from(i).map_err(|_| "arena_only_sky: `index` out of range")?),
        (None, Some(l)) => Target::Layout(u32::try_from(l).map_err(|_| "arena_only_sky: `layout` is not a LayoutId")?),
        _ => return Err("arena_only_sky: exactly one of `index` or `layout`".into()),
    };
    let flag = int("flag").and_then(|f| u16::try_from(f).ok()).ok_or("arena_only_sky: `flag` missing or out of range")?;
    Ok(Some(SkySpec { from, target, flag }))
}

/// The `[arena_only_sky]` of every phase of the pack, by phase id.
pub fn sky_specs(pack: &Pack, defs: &RunDefs) -> (BTreeMap<String, SkySpec>, Vec<String>) {
    let (mut out, mut problems) = (BTreeMap::new(), Vec::new());
    for ph in &defs.phases {
        let Some(f) = pack.file(&format!("phases/{}/decor.toml", ph.id)) else { continue };
        match std::str::from_utf8(&f.bytes).map_err(|e| e.to_string()).and_then(parse_sky) {
            Ok(Some(s)) => {
                out.insert(ph.id.clone(), s);
            }
            Ok(None) => {}
            Err(e) => problems.push(format!("phases/{}/decor.toml: {e}", ph.id)),
        }
    }
    (out, problems)
}

/// `managed_sg` of a territory: order index -> instance id.
pub fn parse_managed(index: &toml::Table, territory: &str) -> BTreeMap<u8, u32> {
    let mut out = BTreeMap::new();
    let t = index.get("territory").and_then(|t| t.as_table()).and_then(|t| t.get(territory)).and_then(|t| t.as_table());
    if let Some(m) = t.and_then(|t| t.get("managed_sg")).and_then(|m| m.as_table()) {
        for (k, v) in m {
            if let (Ok(k), Some(v)) = (k.parse::<u8>(), v.as_integer().and_then(|v| u32::try_from(v).ok())) {
                out.insert(k, v);
            }
        }
    }
    out
}

/// One `decor.toml`. `entries` = `(call, fire_tick)` of the phase's timeline in firing order.
/// The `[[hidden_until]]` tables of one `decor.toml`: `layout` / `layouts` (LayoutIds) and `flag` (mask, non-zero).
pub fn parse_hidden_until(text: &str) -> Result<Vec<HiddenUntil>, String> {
    let root: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let mut out = Vec::new();
    for (n, h) in root.get("hidden_until").and_then(|o| o.as_array()).into_iter().flatten().enumerate() {
        let id = |v: &toml::Value| v.as_integer().and_then(|v| u32::try_from(v).ok()).ok_or_else(|| format!("hidden_until {n}: not a LayoutId"));
        let mut targets = Vec::new();
        if let Some(v) = h.get("layout") {
            targets.push(id(v)?);
        }
        for v in h.get("layouts").map(|v| v.as_array().ok_or_else(|| format!("hidden_until {n}: `layouts` is not an array"))).transpose()?.into_iter().flatten() {
            targets.push(id(v)?);
        }
        let flag = h.get("flag").and_then(|v| v.as_integer()).and_then(|v| u16::try_from(v).ok()).filter(|f| *f != 0).ok_or_else(|| format!("hidden_until {n}: `flag` missing, zero or out of range"))?;
        if targets.is_empty() {
            return Err(format!("hidden_until {n}: no `layout` or `layouts`"));
        }
        out.push(HiddenUntil { targets, flag });
    }
    Ok(out)
}

/// The tick a table names with `at_key` (the `call` of a timeline entry, or "start"), `nth` (which occurrence, default 0)
/// and `after` (seconds from the anchor, negative = before it, rounded to the tick; may fall before the phase's tick 0).
fn anchor_tick(o: &toml::Value, at_key: &str, entries: &[(String, u64)], what: &str) -> Result<i64, String> {
    let at = o.get(at_key).and_then(|v| v.as_str()).ok_or_else(|| format!("{what}: no `{at_key}`"))?;
    let nth = o.get("nth").and_then(|v| v.as_integer()).unwrap_or(0).max(0) as usize;
    let base = if at == "start" {
        0
    } else {
        entries.iter().filter(|(c, _)| c == at).nth(nth).map(|(_, t)| *t).ok_or_else(|| format!("{what}: no entry {at:?} #{nth} in the timeline"))?
    };
    let after = match o.get("after") {
        None => 0.0,
        Some(v) => v.as_float().or_else(|| v.as_integer().map(|i| i as f64)).filter(|s| s.is_finite()).ok_or_else(|| format!("{what}: `after` is not a number"))?,
    };
    Ok(base as i64 + (after * xivsim_sim_core::TICK_HZ as f64).round() as i64)
}

/// A room can change several times while the same mechanics and timeline remain active.
fn parse_rooms(entries: &[(String, u64)], text: &str, exists: impl Fn(&str) -> bool) -> Result<BTreeMap<i64, String>, String> {
    let root: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let mut rooms = BTreeMap::new();
    let Some(list) = root.get("room") else { return Ok(rooms) };
    for (n, cue) in list.as_array().ok_or("room: expected [[room]]")?.iter().enumerate() {
        let id = cue.get("phase").and_then(|p| p.as_str()).filter(|id| !id.trim().is_empty())
            .ok_or_else(|| format!("room {n}: missing phase"))?;
        if !exists(id) {
            return Err(format!("room {n}: no phase {id:?}"));
        }
        let tick = anchor_tick(cue, "at", entries, &format!("room {n}"))?;
        if rooms.insert(tick, id.to_owned()).is_some() {
            return Err(format!("room {n}: two room changes at tick {tick}"));
        }
    }
    Ok(rooms)
}

/// `[start_decor]` of one `decor.toml`: `phase = "<phase id>"` (the level the phase begins in) and `until` (+ `nth`,
/// `after`: the instant it changes to its own, read like an order's `at`). `Ok(None)` without the table.
pub fn parse_start_decor(entries: &[(String, u64)], text: &str) -> Result<Option<StartDecor>, String> {
    let root: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let Some(t) = root.get("start_decor") else { return Ok(None) };
    let from = t.get("phase").and_then(|v| v.as_str()).ok_or("start_decor: no `phase`")?.to_string();
    Ok(Some(StartDecor { from, until: anchor_tick(t, "until", entries, "start_decor")? }))
}

pub fn parse_phase(phase: u8, entries: &[(String, u64)], text: &str) -> Result<Vec<Scheduled>, String> {
    let root: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let mut out = Vec::new();
    for (n, o) in root.get("order").and_then(|o| o.as_array()).into_iter().flatten().enumerate() {
        let int = |k: &str| o.get(k).and_then(|v| v.as_integer());
        let tick = anchor_tick(o, "at", entries, &format!("order {n}"))?;
        let field = |k: &str, max: i64| int(k).filter(|v| (0..=max).contains(v)).ok_or_else(|| format!("order {n}: `{k}` missing or out of range"));
        // `index` (managed slot), or `layout` / `layouts` (LayoutId of placed groups; one order per id, in the list's order)
        let mut targets: Vec<Target> = Vec::new();
        if o.get("index").is_some() {
            targets.push(Target::Index(field("index", 255)? as u8));
        }
        let layout = |v: &toml::Value| v.as_integer().and_then(|v| u32::try_from(v).ok()).map(Target::Layout).ok_or_else(|| format!("order {n}: `layout` is not a LayoutId"));
        if let Some(v) = o.get("layout") {
            targets.push(layout(v)?);
        }
        if let Some(v) = o.get("layouts") {
            for id in v.as_array().ok_or_else(|| format!("order {n}: `layouts` is not an array"))? {
                targets.push(layout(id)?);
            }
        }
        if targets.is_empty() {
            return Err(format!("order {n}: no `index`, `layout` or `layouts`"));
        }
        let (state, flag) = (field("state", 0xFFFF)? as u16, field("flag", 0xFFFF)? as u16);
        out.extend(targets.into_iter().map(|target| Scheduled { phase, tick, order: MapOrder { target, state, flag } }));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn hidden_until_is_parsed_and_refused_when_malformed() {
        let ok = parse_hidden_until("[[hidden_until]]\nlayouts = [5, 6]\nlayout = 4\nflag = 0x20\n").unwrap();
        assert_eq!(ok, vec![HiddenUntil { targets: vec![4, 5, 6], flag: 0x20 }]);
        assert!(parse_hidden_until("[[hidden_until]]\nlayout = 4\n").is_err(), "no flag");
        assert!(parse_hidden_until("[[hidden_until]]\nflag = 1\n").is_err(), "no target");
        assert!(parse_hidden_until("[[hidden_until]]\nlayout = 4\nflag = 0\n").is_err(), "zero mask");
        assert!(parse_hidden_until("x = 1\n").unwrap().is_empty());
    }

    /// The TEA pack's own files: 7 managed groups, the 11 orders of the four `decor.toml`, each on a real timeline entry.
    #[test]
    fn the_tea_pack_orders_parse() {
        let Ok(pack) = xivsim_pack::mount_dir(repo().join("packs/tea")) else { return };
        let defs = pack.run_defs("lpdu").unwrap();
        let idx: toml::Table = std::str::from_utf8(&pack.file("game/index.toml").unwrap().bytes).unwrap().parse().unwrap();
        let (o, problems) = Orders::build(&idx, "887", &pack, &defs);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(o.managed.values().copied().collect::<Vec<_>>(), vec![8126389, 8097137, 8143324, 8151230, 8126427, 8097138, 8197115]);
        // 28 by index + 8 clocks x 2 (start, Temporal Prison - 3.1 s) + 15 on the first clock
        assert_eq!(o.list.len(), 28 + 16 + 15);
        // the clocks are hidden until the enrage by their own timelines (C082, `anim.rs`), not by a `[[hidden_until]]`
        assert!(o.hidden_until.is_empty());
        // P1 -> P4 in order; P1 has no order: the first one is the J Kick's (P2 30.17 s), the instant P2 leaves P1's room (R28)
        assert!(o.list.windows(2).all(|w| (w[0].phase, w[0].tick) <= (w[1].phase, w[1].tick)));
        let j_kick = defs.phases[1].entries.iter().find(|e| e.call == "j_kick").unwrap().fire_tick;
        assert_eq!((o.list[0].phase, o.list[0].tick, o.list[0].order), (1, j_kick as i64, MapOrder { target: Target::Index(7), state: 4, flag: 2 }));
        assert_eq!(o.start_decor, BTreeMap::from([(1, StartDecor { from: "p1".into(), until: j_kick as i64 })]));
        assert_eq!((o.decor_phase(1, j_kick - 1), o.decor_phase(1, j_kick), o.decor_phase(0, 5), o.decor_phase(2, 0)), (Some("p1"), None, None, None));
        // the three P4 orders the replay sent before the phase's tick 0 hang on `fw_cast` (10.8 s) with the replay's gaps
        let hz = xivsim_sim_core::TICK_HZ as f64;
        let fw = defs.phases[3].entries.iter().find(|e| e.call == "fw_cast").unwrap().fire_tick as i64;
        let by_index = |s: &&Scheduled| matches!(s.order.target, Target::Index(_));
        let idx = |s: &Scheduled| match s.order.target {
            Target::Index(i) => i,
            Target::Layout(_) => 0,
        };
        let early: Vec<_> = o.list.iter().filter(by_index).filter(|s| s.phase == 3 && s.tick < 0).map(|s| (idx(s), s.tick - fw)).collect();
        let gap = |s: f64| (s * hz).round() as i64;
        assert_eq!(early, vec![(2, gap(-67.89)), (5, gap(-67.89)), (3, gap(-59.97)), (4, gap(-15.18))]);
        // ... and the enrage's three index orders (not in the clear) fire 43.10 s after the Temporal Prison cast starts (replay)
        let p4 = &defs.phases[3];
        let tp_enrage = p4.entries.iter().find(|e| e.call == "tp_cast").unwrap().fire_tick as i64 + gap(43.1);
        let enrage: Vec<_> = o.list.iter().filter(by_index).filter(|s| s.tick == tp_enrage).map(|s| (idx(s), s.order.flag)).collect();
        assert_eq!(enrage.len(), 3, "{enrage:?}");
        // the enrage orders fire inside the phase (it runs to the end of the prisons, R23)
        let end = p4.entries.iter().map(|e| e.fire_tick).max().unwrap() as i64;
        assert!(tp_enrage <= end);
        // the clear's end orders (boss death) are not played: the only index-6 order of P4 is Alexander's arrival
        assert_eq!(o.list.iter().filter(|s| s.phase == 3 && s.order.target == Target::Index(6)).count(), 1);
        // the clocks (p4-clocks.md): the eight LayoutIds 8150078..8150085, the first one alone for the rest of the sequence
        let ck: Vec<_> = o.list.iter().filter(|s| s.phase == 3 && matches!(s.order.target, Target::Layout(_))).collect();
        assert_eq!(ck.len(), 31);
        assert!(ck.iter().all(|s| s.tick <= end));
        let ids: std::collections::BTreeSet<u32> = ck.iter().filter_map(|s| if let Target::Layout(i) = s.order.target { Some(i) } else { None }).collect();
        assert_eq!(ids, (8150078..=8150085).collect());
        // start of P4: same instant as the phase-change order (index 2), 0001 / 0002 on all eight
        let start: Vec<_> = ck.iter().filter(|s| s.tick == fw + gap(-67.89)).collect();
        assert_eq!((start.len(), start[0].order.state, start[0].order.flag), (8, 1, 2));
        // Temporal Prison - 3.1 s: 0010 / 0020 on all eight; then 0400 / 0840 on the first one only
        let tp = p4.entries.iter().find(|e| e.call == "tp_cast").unwrap().fire_tick as i64;
        let pre: Vec<_> = ck.iter().filter(|s| s.tick == tp + gap(-3.1)).collect();
        assert_eq!((pre.len(), pre[0].order.state, pre[0].order.flag), (8, 0x10, 0x20));
        // during the cast the seven `cka0` clocks start one after the other, 5 s apart, clock k = LayoutId 8150078 + k:
        // 0400 / 0840 (hk_on1 + clock1_on3_a), then 1000 / 2000 (clock1_stop_a) 8.03 s later (p4-enrage-stasis-re.md A.0)
        let of = |id: u32| -> Vec<(i64, u16, u16)> { ck.iter().filter(|s| s.order.target == Target::Layout(id) && s.tick > tp).map(|s| (s.tick - tp, s.order.state, s.order.flag)).collect() };
        let table = [(1.88, 9.91), (6.93, 14.96), (11.91, 19.92), (16.93, 24.97), (21.94, 29.96), (26.93, 34.97), (31.96, 39.97)];
        for (k, (start, stop)) in table.into_iter().enumerate() {
            assert_eq!(of(8150078 + k as u32), vec![(gap(start), 0x0400, 0x0840), (gap(stop), 0x1000, 0x2000)], "clock {k}");
        }
        // the eighth clock (`ckb0`) only gets the enrage order: 1000 / 2000 (clock2_stop_a)
        assert_eq!(of(8150085), vec![(gap(43.1), 0x1000, 0x2000)]);
    }

    #[test]
    fn room_changes_follow_the_clock_in_both_directions() {
        let entries = [("switch".to_owned(), 320), ("switch".to_owned(), 470)];
        let cues = r#"
            [[room]]
            phase = "court"
            at = "start"
            [[room]]
            phase = "bridge"
            at = "switch"
            [[room]]
            phase = "hall"
            at = "switch"
            nth = 1
        "#;
        let rooms = parse_rooms(&entries, cues, |id| matches!(id, "court" | "bridge" | "hall")).unwrap();
        let orders = Orders { rooms: [(4, rooms)].into(), ..Orders::default() };
        assert_eq!(orders.decor_phase(4, 319), Some("court"));
        assert_eq!(orders.upcoming_room(4, 319), Some("bridge"));
        assert_eq!(orders.decor_phase(4, 320), Some("bridge"));
        assert_eq!(orders.upcoming_room(4, 320), Some("hall"));
        assert_eq!(orders.decor_phase(4, 470), Some("hall"));
        assert_eq!(orders.upcoming_room(4, 470), None);
        assert_eq!(orders.decor_phase(4, 0), Some("court"));
        assert_eq!(orders.decor_phase(5, 0), None);
        assert!(parse_rooms(&entries, cues, |_| false).is_err());
        assert!(parse_rooms(&entries, &cues.replace("nth = 1", "nth = 0"), |_| true).is_err());
        assert!(parse_rooms(&[], cues, |_| true).is_err());
    }

    #[test]
    fn dsr_slot_eight_and_rewind_room_follow_the_pack_timeline() {
        use xivsim_sim_core::{fire_tick, PhaseDef, TICK_HZ};

        let dir = repo().join("packs/dsr");
        // The extracted index is local. A source-only CI checkout can run the
        // parser unit tests without it, but a present pack must parse cleanly.
        if !dir.join("pack.toml").is_file() || !dir.join("game/index.toml").is_file() {
            return;
        }
        let pack = xivsim_pack::mount_dir(dir).unwrap();
        let defs = pack.run_defs("lpdu").unwrap();
        let index = pack.file("game/index.toml").unwrap();
        let index: toml::Table = std::str::from_utf8(&index.bytes).unwrap().parse().unwrap();
        let (orders, problems) = Orders::build(&index, "968", &pack, &defs);
        assert!(problems.is_empty(), "{problems:?}");

        let phase = |id: &str| defs.phase(id).unwrap().1;
        let (p1, p2) = (phase("p1"), phase("p2"));
        let (p3, p4, rewind, p5) = (phase("p3"), phase("p4"), phase("intermission"), phase("p5"));
        let call_tick = |phase: &PhaseDef, call: &str| phase.entries.iter().find(|e| e.call == call).unwrap().fire_tick;
        let start_tick = |phase: &PhaseDef, name: &str| (phase.start(name).unwrap().1.t * f64::from(TICK_HZ)).round() as u64;
        let target = Target::Index(8);
        let hreas = 8601603;
        assert_eq!(orders.resolve(target), Some(hreas));

        let for_hreas = |s: &&Scheduled| orders.resolve(s.order.target) == Some(hreas);
        let masks = |phase, tick| {
            orders.list[..orders.due(phase, tick)].iter().filter(for_hreas)
                .map(|s| (s.order.state, s.order.flag)).collect::<Vec<_>>()
        };
        let through_p5: Vec<_> = orders.list.iter().filter(for_hreas).filter(|s| s.phase <= p5.index).collect();
        let [open, close] = through_p5.as_slice() else { panic!("expected one show and one hide for slot 8: {through_p5:?}") };
        let (shown, hidden) = ((0x0001, 0x0002), (0x0004, 0x0008));
        let room_change = |p: &PhaseDef, call: &str, time: f64, from: Option<&str>, to: &str| {
            let tick = call_tick(p, call);
            assert_eq!(tick, fire_tick(time), "{call}");
            assert_eq!(orders.decor_phase(p.index, tick - 1), from, "{call}");
            assert_eq!(orders.upcoming_room(p.index, tick - 1), Some(to), "{call}");
            assert_eq!(orders.decor_phase(p.index, tick), Some(to), "{call}");
            tick
        };
        room_change(p1, "weather_thordan", 166.11, None, "p2");
        let courtyard = room_change(p2, "courtyard", 202.80, None, "p3");
        let bridge = room_change(rewind, "return_to_bridge", 12.03, Some("p4"), "p1");
        let incarnation = room_change(rewind, "incarnation_room", 78.42, Some("p1"), "p5");
        room_change(p5, "wyrms_room", 178.62, None, "p6");

        // The group opens a second after entering the courtyard, then stays on
        // across both combat phases and the first seconds of Rewind.
        let show = courtyard + u64::from(TICK_HZ);
        let hide = bridge - (3.02 * f64::from(TICK_HZ)).round() as u64;
        assert_eq!((open.phase, open.tick, open.order.state, open.order.flag), (p2.index, show as i64, shown.0, shown.1));
        assert_eq!((close.phase, close.tick, close.order.state, close.order.flag), (rewind.index, hide as i64, hidden.0, hidden.1));
        assert!(masks(p2.index, show - 1).is_empty());
        assert_eq!(masks(p2.index, show), [shown]);
        assert_eq!(masks(p3.index, 0), [shown]);
        assert_eq!(masks(p3.index, start_tick(p3, "lance")), [shown]);
        for tick in [0, start_tick(p4, "dives"), call_tick(p4, "eyes_die")] {
            assert_eq!(masks(p4.index, tick), [shown]);
        }
        assert_eq!(orders.decor_phase(rewind.index, 0), Some("p4"));
        assert_eq!(masks(rewind.index, hide - 1), [shown]);
        assert_eq!(masks(rewind.index, hide), [shown, hidden]);
        assert_eq!(orders.decor_phase(rewind.index, hide), Some("p4"));
        assert_eq!(orders.decor_phase(rewind.index, start_tick(rewind, "pierce")), Some("p1"));
        let terminal_rewind_tick = fire_tick(rewind.last_entry_t() + 0.5) + 1;
        assert_eq!(orders.decor_phase(rewind.index, terminal_rewind_tick), Some("p5"));
        for tick in [bridge, start_tick(rewind, "pierce"), incarnation, terminal_rewind_tick] {
            assert_eq!(masks(rewind.index, tick), [shown, hidden]);
        }
        for tick in [0, start_tick(p5, "death")] {
            assert_eq!(orders.decor_phase(p5.index, tick), None);
            assert_eq!(masks(p5.index, tick), [shown, hidden]);
        }
    }

    /// The clock group `cka0` as the clock orders read it: bit 1 / 5 / 6 / 11 of the flag are `clock1_on_a`, `clock1_on2_a`,
    /// `hk_on1`, `clock1_on3_a`; the default timeline is `clock1_off`; `clock1_on3_a` turns `gear0`; the VFX 19..22 are
    /// started / stopped by C058 / C059; the sub-groups `cka1` (instance 1) and `cka2` are placed and resolve to their files.
    #[test]
    fn cka0_slots_read_as_the_clock_orders_need() {
        use xivsim_xivformats::layer::InstanceKind;
        use xivsim_xivformats::sgb::{SgbFile, TlItem};
        let base = repo().join("packs/tea/game/bg/ex1/02_dra_d2/shared/for_bg");
        let Ok(b) = std::fs::read(base.join("sgbg_d2az_p4_cka0.sgb")) else { return };
        let s = SgbFile::parse(&b).unwrap();
        let (clips, slots) = (s.clips(), s.slots().unwrap());
        let name = |k: usize| slots[k].and_then(|c| clips[c].name.clone());
        assert_eq!([1, 5, 6, 11].map(name), ["clock1_on_a", "clock1_on2_a", "hk_on1", "clock1_on3_a"].map(|n| Some(n.to_string())));
        assert_eq!(s.default_timeline().and_then(|c| clips[c].name.clone()).as_deref(), Some("clock1_off"));
        // what the timelines of the three masks do
        let items = |n: &str| -> Vec<(Option<u32>, TlItem)> { clips.iter().filter(|c| c.name.as_deref() == Some(n)).flat_map(|c| c.actors.iter().flat_map(|a| a.items.iter().map(|t| (a.target, t.item.clone())))).collect() };
        let vfx_started = |n: &str| items(n).iter().filter(|(_, i)| matches!(i, TlItem::VfxStart { .. })).count();
        let vfx_stopped = |n: &str| items(n).iter().filter(|(_, i)| matches!(i, TlItem::VfxStop { .. } | TlItem::VfxCut)).count();
        println!("on2_a start {} stop {}; hk_on1 start {} stop {}; on3_a start {} stop {}; off start {} stop {}", vfx_started("clock1_on2_a"), vfx_stopped("clock1_on2_a"), vfx_started("hk_on1"), vfx_stopped("hk_on1"), vfx_started("clock1_on3_a"), vfx_stopped("clock1_on3_a"), vfx_started("clock1_off"), vfx_stopped("clock1_off"));
        let on3 = clips.iter().find(|c| c.name.as_deref() == Some("clock1_on3_a")).unwrap();
        assert!(on3.actors.iter().any(|a| a.target == Some(5) && !a.curves.is_empty()), "gear0 (instance 5) turns in clock1_on3_a");
        // the nested chain: cka0 places cka1 (instance 1) and the VFX 0x13..0x16
        let inst: Vec<_> = s.layers().flat_map(|l| l.instances.iter()).map(|i| (i.instance_id, matches!(i.kind, InstanceKind::SharedGroup(_)), matches!(i.kind, InstanceKind::Vfx(_)))).collect();
        assert!(inst.contains(&(1, true, false)));
        assert!((0x13..=0x16).all(|v| inst.contains(&(v, false, true))));
        for f in ["sgbg_d2az_p4_cka1.sgb", "sgbg_d2az_p4_cka2.sgb"] {
            assert!(SgbFile::parse(&std::fs::read(base.join(f)).unwrap()).is_ok(), "{f}");
        }
    }

    /// `[arena_only_sky]`: parsed, refused when malformed; the TEA pack gives P1 and P2 the sky of P3's group (managed slot 2,
    /// the steady state of `p3_stg_move_a`), which leaves the sky `b0991sky02` running and the two others stopped.
    #[test]
    fn arena_only_sky_is_read_and_its_steady_state_is_the_move_timeline() {
        let ok = parse_sky("[arena_only_sky]\nphase = \"p3\"\nindex = 2\nflag = 0x20\n").unwrap();
        assert_eq!(ok, Some(SkySpec { from: "p3".into(), target: Target::Index(2), flag: 0x20 }));
        assert_eq!(parse_sky("[[order]]\nat = \"start\"\n").unwrap(), None);
        assert!(parse_sky("[arena_only_sky]\nphase = \"p3\"\nflag = 1\n").is_err());
        assert!(parse_sky("[arena_only_sky]\nphase = \"p3\"\nindex = 2\nlayout = 5\nflag = 1\n").is_err());
        assert!(parse_sky("[arena_only_sky]\nindex = 2\nflag = 1\n").is_err());
        let Ok(pack) = xivsim_pack::mount_dir(repo().join("packs/tea")) else { return };
        let defs = pack.run_defs("lpdu").unwrap();
        let (sky, problems) = sky_specs(&pack, &defs);
        assert!(problems.is_empty(), "{problems:?}");
        let want = SkySpec { from: "p3".into(), target: Target::Index(2), flag: 0x20 };
        assert_eq!(sky.get("p1"), Some(&want));
        assert_eq!(sky.get("p2"), Some(&want));
        // P3 and P4 declare their own group (the sky of the phase itself, kept by `hide_level_fx`): P4's is managed slot 5
        // (`p4_boss0`, the `b1739blk01_u` effect)
        assert_eq!(sky.get("p3"), Some(&want));
        assert_eq!(sky.get("p4"), Some(&SkySpec { from: "p4".into(), target: Target::Index(5), flag: 0x2 }));
        // the data: slot 5 of the group is `p3_stg_move_a` (starts 13, stops 14 and 15)
        let Ok(b) = std::fs::read(repo().join("packs/tea/game/bg/ex1/02_dra_d2/shared/for_bg/sgbg_d2az_p3_bos00.sgb")) else { return };
        let s = xivsim_xivformats::sgb::SgbFile::parse(&b).unwrap();
        let (clips, slots) = (s.clips(), s.slots().unwrap());
        let name = |k: usize| slots[k].and_then(|c| clips[c].name.clone());
        assert_eq!(name(5).as_deref(), Some("p3_stg_move_a"));
        let st = super::super::anim::steady_vfx(&clips, &slots, 0x20);
        assert_eq!(st, BTreeMap::from([(13, (true, vec![])), (14, (false, vec![])), (15, (false, vec![]))]));
    }

    #[test]
    fn orders_address_layouts() {
        let entries = vec![("a".to_string(), 10)];
        let text = "[[order]]\nat = \"a\"\nlayouts = [8150078, 8150079]\nstate = 1\nflag = 2\n[[order]]\nat = \"a\"\nlayout = 5\nstate = 1\nflag = 2\n";
        let v = parse_phase(0, &entries, text).unwrap();
        let t: Vec<_> = v.iter().map(|s| s.order.target).collect();
        assert_eq!(t, vec![Target::Layout(8150078), Target::Layout(8150079), Target::Layout(5)]);
        let o = Orders { managed: BTreeMap::from([(2, 77)]), list: v, ..Default::default() };
        assert_eq!((o.resolve(Target::Index(2)), o.resolve(Target::Index(3)), o.resolve(Target::Layout(5))), (Some(77), None, Some(5)));
        assert_eq!(o.driven(), vec![5, 77, 8150078, 8150079]);
        assert!(parse_phase(0, &entries, "[[order]]\nat = \"a\"\nstate = 1\nflag = 2\n").is_err());
        assert!(parse_phase(0, &entries, "[[order]]\nat = \"a\"\nlayouts = [-1]\nstate = 1\nflag = 2\n").is_err());
    }

    /// Which VFX each timeline of the seven groups starts and stops (C058 / C059 / C140), against the effects the group
    /// holds: `cargo test -p xivsim-app --target-dir target-ui survey_order_timelines -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn survey_order_timelines() {
        use xivsim_xivformats::layer::InstanceKind;
        use xivsim_xivformats::sgb::{SgbFile, TlItem};
        let base = repo().join("packs/tea/game/bg/ex1/02_dra_d2/shared");
        for (idx, f) in [(1, "for_vfx/sgvf_d2az_b1724"), (2, "for_bg/sgbg_d2az_p3_bos00"), (3, "for_bg/sgbg_d2a0_ac_alx00"), (4, "for_bg/sgbg_d2az_p4_sky0"), (5, "for_bg/sgbg_d2az_p4_boss0"), (6, "for_bg/sgbg_d2az_al_alx00"), (7, "for_vfx/sgvf_d2az_b1745")] {
            let Ok(b) = std::fs::read(base.join(format!("{f}.sgb"))) else { continue };
            let s = SgbFile::parse(&b).unwrap();
            let vfx: Vec<u32> = s.layers().flat_map(|l| l.instances.iter()).filter(|i| matches!(&i.kind, InstanceKind::Vfx(v) if !v.asset_path.is_empty())).map(|i| i.instance_id).collect();
            println!("index {idx} {f}: vfx instances {vfx:?}");
            // per VFX instance: its effect's trigger records (`Scheduler.triggers`: the timeline each names, -1 = none) and
            // its scheduler items (what an IsAutoPlay effect starts by itself)
            for l in s.layers() {
                for i in &l.instances {
                    let InstanceKind::Vfx(v) = &i.kind else { continue };
                    let p = base.join("../common/vfx/eff").join(v.asset_path.rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase());
                    let Ok(bytes) = std::fs::read(&p) else { println!("  vfx {} {:?}: file missing", i.instance_id, v.asset_path); continue };
                    let a = xivsim_xivformats::avfx::AvfxFile::parse(&bytes).unwrap();
                    let sch = a.schedulers.first();
                    let trig: Vec<i32> = sch.map(|s| s.triggers.iter().map(|t| t.timeline).collect()).unwrap_or_default();
                    println!("  vfx {} {:?} auto {} items {} trigger records (timeline per record) {trig:?}", i.instance_id, v.asset_path.rsplit(['/', '\\']).next().unwrap_or(""), v.is_auto_play, sch.map_or(0, |s| s.items.len()));
                }
            }
            for (k, c) in s.clips().iter().enumerate() {
                let (mut on, mut off) = (vec![], vec![]);
                for a in &c.actors {
                    for t in &a.items {
                        match t.item {
                            TlItem::VfxStart { arg, flag } => on.push((a.target, t.time, format!("C058({arg},{flag})"))),
                            TlItem::VfxStop { arg } => off.push((a.target, t.time, format!("C059({arg})"))),
                            TlItem::VfxCut => off.push((a.target, t.time, "C140".to_string())),
                            _ => {}
                        }
                    }
                }
                println!("  tl {k} {:?} len {}: start {on:?} stop {off:?}", c.name, c.length);
            }
        }
    }

    /// The data behind `C059` argument N = trigger record N - 1: in the seven groups every C059 argument is in 1..=(the number
    /// of trigger records the targeted effect defines), and an argument above 1 names a record that plays a timeline.
    #[test]
    fn c059_arguments_name_trigger_records_of_their_effect() {
        use xivsim_xivformats::layer::InstanceKind;
        use xivsim_xivformats::sgb::{SgbFile, TlItem};
        let base = repo().join("packs/tea/game/bg/ex1/02_dra_d2/shared");
        let mut seen = 0;
        for f in ["for_vfx/sgvf_d2az_b1724", "for_bg/sgbg_d2az_p3_bos00", "for_bg/sgbg_d2a0_ac_alx00", "for_bg/sgbg_d2az_p4_boss0", "for_bg/sgbg_d2az_al_alx00"] {
            let Ok(b) = std::fs::read(base.join(format!("{f}.sgb"))) else { continue };
            let s = SgbFile::parse(&b).unwrap();
            let mut records = std::collections::BTreeMap::new();
            for l in s.layers() {
                for i in &l.instances {
                    let InstanceKind::Vfx(v) = &i.kind else { continue };
                    let p = base.join("../common/vfx/eff").join(v.asset_path.rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase());
                    let a = xivsim_xivformats::avfx::AvfxFile::parse(&std::fs::read(p).unwrap()).unwrap();
                    records.insert(i.instance_id, a.schedulers.first().map(|s| s.triggers.iter().map(|t| t.timeline).collect::<Vec<_>>()).unwrap_or_default());
                }
            }
            for c in s.clips() {
                for a in &c.actors {
                    for t in &a.items {
                        let (TlItem::VfxStop { arg }, Some(id)) = (&t.item, a.target) else { continue };
                        let recs = &records[&id];
                        let n = recs.iter().take_while(|t| **t >= -1).count().min(recs.iter().rposition(|t| *t >= 0).map_or(0, |p| p + 1));
                        assert!((1..=n as u32).contains(arg), "{f} {:?} instance {id}: C059({arg}) with {n} records", c.name);
                        assert!(*arg == 1 || recs[*arg as usize - 1] >= 0, "{f} {:?} instance {id}: C059({arg}) names no timeline", c.name);
                        seen += 1;
                    }
                }
            }
        }
        assert!(seen == 0 || seen >= 20, "{seen}");
    }

    /// What the groups hold and what their timelines target (sky of P3 / P4, Alexander's backdrop): instances with their
    /// VFX path / `IsAutoPlay` / `ObSetEnable`, then per timeline the items by target instance:
    /// `cargo test -p xivsim-app --target-dir target-ui survey_sky_groups -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn survey_sky_groups() {
        use xivsim_xivformats::layer::InstanceKind;
        use xivsim_xivformats::sgb::SgbFile;
        let base = repo().join("packs/tea/game/bg/ex1/02_dra_d2/shared/for_bg");
        for f in std::env::var("SURVEY").unwrap_or_default().split(',').filter(|f| !f.is_empty()) {
            let Ok(b) = std::fs::read(base.join(format!("{f}.sgb"))) else { continue };
            let s = SgbFile::parse(&b).unwrap();
            println!("== {f}");
            for l in s.layers() {
                let off: Vec<_> = l.ob_set_enable_referenced.iter().map(|e| (e.asset_type, e.instance_id, e.ob_set_enable)).collect();
                println!(" layer {:?} ObSetEnable {off:?}", l.name);
                for i in &l.instances {
                    match &i.kind {
                        InstanceKind::Vfx(v) => println!("  vfx {} {:?} auto {}", i.instance_id, v.asset_path, v.is_auto_play),
                        InstanceKind::SharedGroup(g) => println!("  sg {} {:?} door {} rot {} auto {} loop {}", i.instance_id, g.asset_path, g.initial_door_state, g.initial_rotation_state, g.random_timeline_auto_play, g.random_timeline_loop_playback),
                        InstanceKind::Bg(g) => println!("  bg {} {:?}", i.instance_id, g.asset_path),
                        _ => {}
                    }
                }
            }
            for (k, c) in s.clips().iter().enumerate() {
                println!(" tl {k} {:?} len {}", c.name, c.length);
                for a in &c.actors {
                    let items: Vec<_> = a.items.iter().map(|t| format!("{}:{:?}", t.time, t.item)).collect();
                    println!("   target {:?} curves {} items {items:?}", a.target, a.curves.len());
                }
            }
        }
    }

    #[test]
    fn managed_sg_resolves_the_index() {
        let idx: toml::Table = r#"
[territory."887"]
managed_sg = { 1 = 8126389, 7 = 8197115 }
"#
        .parse()
        .unwrap();
        let o = Orders { managed: parse_managed(&idx, "887"), list: vec![], ..Default::default() };
        assert_eq!((o.instance(1), o.instance(7), o.instance(2)), (Some(8126389), Some(8197115), None));
        assert!(parse_managed(&idx, "1").is_empty());
    }

    #[test]
    fn orders_anchor_on_timeline_entries() {
        let entries = vec![("a".to_string(), 10), ("end".to_string(), 600), ("end".to_string(), 900)];
        let text = r#"
[[order]]
at = "end"
nth = 1
index = 4
state = 0x0004
flag = 4
[[order]]
at = "start"
index = 1
state = 1
flag = 2
"#;
        let v = parse_phase(2, &entries, text).unwrap();
        assert_eq!(v[0], Scheduled { phase: 2, tick: 900, order: MapOrder { target: Target::Index(4), state: 4, flag: 4 } });
        assert_eq!(v[1].tick, 0);
        let hz = xivsim_sim_core::TICK_HZ as f64;
        let w = parse_phase(0, &entries, "[[order]]\nat = \"a\"\nafter = 6.13\nindex = 1\nstate = 1\nflag = 1\n[[order]]\nat = \"a\"\nafter = -0.06\nindex = 1\nstate = 1\nflag = 1\n[[order]]\nat = \"start\"\nafter = -3\nindex = 1\nstate = 1\nflag = 1\n").unwrap();
        assert_eq!((w[0].tick, w[1].tick, w[2].tick), (10 + (6.13 * hz).round() as i64, 10 - (0.06 * hz).round() as i64, -(3.0 * hz) as i64));
        assert!(parse_phase(0, &entries, "[[order]]\nat = \"a\"\nafter = \"x\"\nindex = 1\nstate = 1\nflag = 1\n").is_err());
        assert!(parse_phase(0, &entries, "[[order]]\nat = \"nope\"\nindex = 1\nstate = 1\nflag = 1\n").is_err());
        assert!(parse_phase(0, &entries, "[[order]]\nat = \"a\"\nindex = 1\nstate = 70000\nflag = 1\n").is_err());
    }

    #[test]
    fn due_counts_the_orders_reached() {
        let s = |phase, tick| Scheduled { phase, tick, order: MapOrder { target: Target::Index(1), state: 1, flag: 1 } };
        let o = Orders { managed: BTreeMap::new(), list: vec![s(0, 100), s(1, 0), s(1, 50)], ..Default::default() };
        assert_eq!([o.due(0, 99), o.due(0, 100), o.due(1, 0), o.due(1, 49), o.due(1, 50), o.due(3, 0)], [0, 1, 2, 2, 3, 3]);
    }
}
