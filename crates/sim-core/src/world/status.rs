//! Statuses (01 §8).

use crate::defs::RunDefs;
use crate::event::SimEvent;
use crate::sim::SimError;
use crate::types::{EntityRef, NpcId, Slot};
use crate::world::{Status, World};

/// Where `get_aura` found a player status (see `World::first_named`).
enum Found {
    /// index in `Player::statuses`
    Live(usize),
    /// in `Player::queued_statuses` (freed this tick)
    Queued,
    /// index in `Player::expired_statuses`
    Expired(usize),
}

impl World {
    fn status_sid(defs: &RunDefs, name: &str, variant: u8) -> Result<u32, SimError> {
        let def = defs.status_defs.get(name).ok_or_else(|| SimError::unknown("status", name))?;
        def.ids
            .get(variant as usize)
            .copied()
            .ok_or_else(|| SimError::unknown("status variant", &format!("{name}[{variant}]")))
    }

    fn statuses_mut(&mut self, tgt: EntityRef) -> Result<&mut Vec<Status>, SimError> {
        match tgt {
            EntityRef::Player(s) => Ok(&mut self.player_mut(s).statuses),
            EntityRef::Npc(id) => {
                self.npc_mut(id).map(|n| &mut n.statuses).ok_or_else(|| SimError::unknown("npc", &format!("{id:?}")))
            }
        }
    }

    pub fn statuses(&self, tgt: EntityRef) -> &[Status] {
        match tgt {
            EntityRef::Player(s) => &self.player(s).statuses,
            EntityRef::Npc(id) => self.npc(id).map(|n| n.statuses.as_slice()).unwrap_or(&[]),
        }
    }

    fn new_status(&mut self, defs: &RunDefs, tgt: EntityRef, name: &str, duration: f64, stacks: u32, variant: u8)
        -> Result<Status, SimError> {
        let sid = Self::status_sid(defs, name, variant)?;
        // Target must exist before the event is emitted.
        self.statuses_mut(tgt)?;
        self.emit(SimEvent::StatusAdded { tgt, sid, dur: duration, src: None });
        let param = self.pending_params.remove(&(tgt, sid));
        let applied_tick = self.clock.phase_tick;
        let applied_run_tick = self.clock.run_tick;
        let order = self.next_seq();
        Ok(Status {
            sid,
            name: name.to_string(),
            variant,
            stacks,
            duration,
            applied_tick,
            applied_run_tick,
            param,
            source: None,
            order,
        })
    }

    /// `add_status` (SEQ:410-413, 01 §8.1): emits `StatusAdded { src: None }` FIRST, then adds the status.
    /// Players: if `stacks > 1` and a status of the same name exists, stacks are added to it when it is stackable
    /// (member_container.gd:46-57, debuff.gd:65-69), nothing otherwise; else a NEW status is added even when the name
    /// exists (duplicate possible, SPEC §3.7). `stacks` is stored as 0 when not stackable (journal "stacks":0, measured).
    /// NPCs: kept per SID like the recorder (REC:131-134): a second add of the same SID replaces the first in place.
    pub fn add_status(&mut self, defs: &RunDefs, tgt: EntityRef, name: &str, duration: f64, stacks: u32, variant: u8)
        -> Result<(), SimError> {
        let stackable = stacks > 1;
        let status = self.new_status(defs, tgt, name, duration, if stackable { stacks } else { 0 }, variant)?;
        match tgt {
            EntityRef::Player(s) => {
                if stackable {
                    // get_aura: the first child of that name, a Debuff freed this frame included (member_container.gd:50)
                    match self.first_named(s, name) {
                        Some(Found::Live(i)) => {
                            let existing = &mut self.player_mut(s).statuses[i];
                            if existing.stacks > 0 {
                                existing.stacks += stacks;
                            }
                            return Ok(());
                        }
                        Some(_) => return Ok(()), // add_stack on a node being freed: nothing left in the sample
                        None => {}
                    }
                }
                self.player_mut(s).statuses.push(status);
            }
            EntityRef::Npc(_) => {
                let list = self.statuses_mut(tgt)?;
                if let Some(existing) = list.iter_mut().find(|s| s.sid == status.sid) {
                    *existing = status;
                } else {
                    list.push(status);
                }
            }
        }
        Ok(())
    }

    /// Add stacks to a single aura and restart its full duration, returning the new stack count.
    pub fn stack_status(&mut self, defs: &RunDefs, tgt: EntityRef, name: &str, duration: f64, stacks: u32)
        -> Result<u32, SimError> {
        let tick = self.clock.run_tick;
        let existing = self.statuses(tgt).iter().find(|s| s.name == name && !s.expired(tick));
        let total = existing.map_or(0, |s| s.stacks.max(1)).saturating_add(stacks);
        let previous_order = existing.map(|s| s.order);
        let mut status = self.new_status(defs, tgt, name, duration, total, 0)?;
        if let Some(order) = previous_order {
            status.order = order;
        }
        let statuses = self.statuses_mut(tgt)?;
        // The legacy API may have left duplicates of this status. Keep only the aura being refreshed.
        statuses.retain(|s| s.name != name || Some(s.order) == previous_order);
        if let Some(existing) = statuses.iter_mut().find(|s| s.name == name) {
            *existing = status;
        } else {
            statuses.push(status);
        }
        Ok(total)
    }

    /// The status `get_aura(name)` returns (member_container.gd:124-130): the first child of the aura container with
    /// that name in insertion order, among the live statuses, those removed this tick (`queued_statuses`) and those
    /// that expired at the previous tick (`expired_statuses`): Godot keeps a node freed by `queue_free` until the end of
    /// its frame.
    fn first_named(&self, s: Slot, name: &str) -> Option<Found> {
        let p = self.player(s);
        let live = p.statuses.iter().enumerate().filter(|(_, x)| x.name == name).map(|(i, x)| (x.order, Found::Live(i)));
        let queued = p.queued_statuses.iter().filter(|x| x.name == name).map(|x| (x.order, Found::Queued));
        let expired = p.expired_statuses.iter().enumerate().filter(|(_, x)| x.name == name).map(|(i, x)| (x.order, Found::Expired(i)));
        live.chain(queued).chain(expired).min_by_key(|(o, _)| *o).map(|(_, f)| f)
    }

    /// `remove_debuff(name)` of a player (member_container.gd:69-74): `queue_free` of the first child of that name. A live
    /// status leaves the sample at once and stays findable until the end of the tick; one already freed is freed again
    /// (nothing changes). Returns the SID of the status found.
    fn free_first_named(&mut self, s: Slot, name: &str) -> Option<u32> {
        match self.first_named(s, name)? {
            Found::Live(i) => {
                let p = self.player_mut(s);
                let st = p.statuses.remove(i);
                let sid = st.sid;
                p.queued_statuses.push(st);
                Some(sid)
            }
            Found::Queued => None,
            Found::Expired(i) => {
                // expired and freed by its timer: a second free changes nothing; it is no longer found afterwards
                // (behaviour kept from the measured P4:867-868 case, 09 "tea-p4" n° 2)
                self.player_mut(s).expired_statuses.remove(i);
                None
            }
        }
    }

    /// Step 0: the Debuff nodes freed during the previous tick are gone (end of their Godot frame).
    pub(crate) fn drop_queued_statuses(&mut self) {
        for s in Slot::ALL {
            self.player_mut(s).queued_statuses.clear();
        }
    }

    /// `remove_status` (SEQ:416-418): emits `StatusRemoved` then removes the FIRST status of that name, whatever its
    /// variant. The SID of the event is `ids[variant]` when given, else the SID of that first status (or `ids[0]`).
    /// NPCs: removed by SID (REC:140-141).
    pub fn remove_status(&mut self, defs: &RunDefs, tgt: EntityRef, name: &str, variant: Option<u8>)
        -> Result<(), SimError> {
        let sid = match variant {
            Some(v) => Self::status_sid(defs, name, v)?,
            None => match self.first_status(tgt, name) {
                Some(s) => s.sid,
                None => Self::status_sid(defs, name, 0)?,
            },
        };
        self.statuses_mut(tgt)?;
        self.emit(SimEvent::StatusRemoved { tgt, sid });
        match tgt {
            EntityRef::Player(s) => {
                self.free_first_named(s, name);
            }
            EntityRef::Npc(_) => {
                let list = self.statuses_mut(tgt)?;
                if let Some(i) = list.iter().position(|s| s.sid == sid) {
                    list.remove(i);
                }
            }
        }
        Ok(())
    }

    /// The status `get_aura(name)` finds for a player (see `first_named`), the first live one of that name for an NPC.
    fn first_status(&self, tgt: EntityRef, name: &str) -> Option<&Status> {
        match tgt {
            EntityRef::Player(s) => {
                let p = self.player(s);
                match self.first_named(s, name)? {
                    Found::Live(i) => p.statuses.get(i),
                    Found::Queued => p.queued_statuses.iter().filter(|x| x.name == name).min_by_key(|x| x.order),
                    Found::Expired(i) => p.expired_statuses.get(i),
                }
            }
            EntityRef::Npc(_) => self.statuses(tgt).iter().find(|s| s.name == name),
        }
    }

    /// `remove_status(target, name, status_id)` with the journaled SID given by the caller: SEQ:416-418 takes the name
    /// and the SID as two independent arguments, and a site may pass a SID that is not the status' own (P2:1629 passes 0
    /// for every Nisi / Judgment letter). Emits `StatusRemoved { sid }`, then removes the FIRST status of that name.
    pub fn remove_status_as(&mut self, tgt: EntityRef, name: &str, sid: u32) -> Result<(), SimError> {
        self.statuses_mut(tgt)?;
        self.emit(SimEvent::StatusRemoved { tgt, sid });
        match tgt {
            EntityRef::Player(s) => {
                self.free_first_named(s, name);
            }
            EntityRef::Npc(_) => {
                let list = self.statuses_mut(tgt)?;
                if let Some(i) = list.iter().position(|s| s.name == name) {
                    list.remove(i);
                }
            }
        }
        Ok(())
    }

    /// `status_param` (P4:1744): `StatusParam` event, the param is attached to the next `add_status` of the same
    /// target and SID (REC:55-57, REC:125-126).
    pub fn status_param(&mut self, defs: &RunDefs, tgt: EntityRef, name: &str, param: u32, variant: u8)
        -> Result<(), SimError> {
        let sid = Self::status_sid(defs, name, variant)?;
        self.statuses_mut(tgt)?;
        self.pending_params.insert((tgt, sid), param);
        self.emit(SimEvent::StatusParam { tgt, sid, param });
        Ok(())
    }

    /// `character.remove_debuff(name)` without event (SEQ:871-872): first status of that name; `StatusReplaced` is
    /// emitted for clients only (not journaled).
    pub fn replace_status_silently(&mut self, slot: Slot, name: &str) {
        if let Some(sid) = self.free_first_named(slot, name) {
            self.emit(SimEvent::StatusReplaced { tgt: EntityRef::Player(slot), sid });
        }
    }

    /// `has_debuff(name)`: by logical name, every variant; a status removed during this tick or expired at step 6 of the
    /// previous one is still found (`Player::queued_statuses`, `Player::expired_statuses`).
    pub fn has_status(&self, tgt: EntityRef, name: &str) -> bool {
        self.first_status(tgt, name).is_some()
    }

    /// Variant of the FIRST status of that name (02 §5.3 `status_variant`).
    pub fn status_variant(&self, tgt: EntityRef, name: &str) -> Option<u8> {
        self.first_status(tgt, name).map(|s| s.variant)
    }

    /// Stacks of the first status of that name (`get_debuff_stacks`, member_container.gd:116-120); 0 if absent.
    pub fn status_stacks(&self, tgt: EntityRef, name: &str) -> u32 {
        self.first_status(tgt, name).map(|s| s.stacks).unwrap_or(0)
    }

    /// Step 6: player statuses whose icon timer ran out disappear WITHOUT `status_removed` (debuff.gd:85-92,
    /// SPEC §12.7); `StatusExpired` is emitted instead. An NPC status ends the same way at its duration (replay: status
    /// 2195 on the beta projections is applied for 4.000 s and gone 4.02 s later, `ref/p4_actlog/beta.md:22` and `:90`),
    /// silently too: a script that removes it earlier still emits `status_removed`. A duration of 0 never expires.
    pub(crate) fn expire_statuses(&mut self) {
        let now = self.clock.run_tick;
        let mut npc_expired: Vec<(NpcId, u32)> = Vec::new();
        for (i, s) in self.npcs.iter_mut().enumerate() {
            let gen = s.gen;
            if let Some(n) = s.npc.as_mut() {
                n.statuses.retain(|st| {
                    if st.expired(now) {
                        npc_expired.push((NpcId { index: i as u32, gen }, st.sid));
                        false
                    } else {
                        true
                    }
                });
            }
        }
        for (id, sid) in npc_expired {
            self.emit(SimEvent::StatusExpired { tgt: EntityRef::Npc(id), sid });
        }
        for slot in Slot::ALL {
            let mut expired = Vec::new();
            let p = self.player_mut(slot);
            p.expired_statuses.clear();
            p.statuses.retain(|s| {
                if s.expired(now) {
                    expired.push(s.clone());
                    false
                } else {
                    true
                }
            });
            let sids: Vec<u32> = expired.iter().map(|s| s.sid).collect();
            self.player_mut(slot).expired_statuses = expired;
            for sid in sids {
                self.emit(SimEvent::StatusExpired { tgt: EntityRef::Player(slot), sid });
            }
        }
    }
}
