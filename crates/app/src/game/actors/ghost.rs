//! NPCs that die before they leave (docs/tech/animation.md §2): the sim sends `NpcFx { fx: "die", step: linger ticks }`
//! (script `remove_npc(key, #{ fx: "die", linger })` or `npc_fx(key, "die", 0)`) and, for a removal, `NpcRemoved` right
//! after. A living NPC that dies plays the death clip of its model; one that is removed after dying stays on screen as a
//! ghost (a model instance on a root of its own, at the last place the view showed it) for `linger`, since the view no
//! longer lists it. A removal without a death leaves at once: that is what the game does when the server despawns an
//! actor (no clip, no fade); any fade the game adds is OPEN, none is drawn.
//!
//! Reads the client's events and view only; the clock is the phase clock the rest of the animation uses.

use std::collections::BTreeMap;

use bevy::prelude::*;
use xivsim_sim_core::view::NpcView;
use xivsim_sim_core::{NpcId, SimEvent, Vec2 as GVec2};

use super::index::ModelKey;

/// The last view of an NPC and what is known about its death.
#[derive(Clone, Debug)]
pub struct Memo {
    pub key: ModelKey,
    pub model_id: Option<String>,
    pub pos: GVec2,
    pub y: f64,
    pub face: f64,
    /// phase time of its `NpcFx die`
    pub died: Option<f64>,
    /// seconds it stays after the removal
    pub linger: f64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_sim_core::StampedEvent;

    fn ev(tick: u64, ev: SimEvent) -> StampedEvent {
        StampedEvent { frame: tick, phase_tick: tick, pull_offset: 0.0, ev }
    }


    #[test]
    fn a_removal_after_die_leaves_a_ghost_a_plain_removal_does_not() {
        let (a, b) = (NpcId { index: 1, gen: 0 }, NpcId { index: 2, gen: 0 });
        let mut w = DeathWatch::default();
        let key = ModelKey::Npc(1);
        let epoch = (0, 1);
        w.events(epoch, 0.0, &[], &[]);
        w.note(a, key.clone(), None, GVec2::new(1.0, 2.0), 0.0, 90.0);
        w.note(b, key, None, GVec2::new(3.0, 4.0), 0.0, 0.0);
        let out = w.events(
            epoch,
            1.0,
            &[],
            &[ev(60, SimEvent::NpcFx { id: a, fx: "die".into(), step: 180 }), ev(60, SimEvent::NpcRemoved { id: a }), ev(61, SimEvent::NpcRemoved { id: b })],
        );
        assert_eq!(out.len(), 1, "only the NPC that died leaves a ghost");
        let (id, r) = &out[0];
        assert_eq!(*id, a);
        assert_eq!((r.memo.died, r.memo.linger, r.at), (Some(1.0), 3.0, 1.0));
        assert_eq!(r.memo.pos, GVec2::new(1.0, 2.0));
        assert!(w.died(a).is_none(), "the memo goes with the removal");
    }

    #[test]
    fn a_living_npc_that_dies_is_dead_from_the_event() {
        let a = NpcId { index: 1, gen: 0 };
        let mut w = DeathWatch::default();
        w.events((0, 1), 0.0, &[], &[]);
        w.note(a, ModelKey::Npc(1), None, GVec2::new(0.0, 0.0), 0.0, 0.0);
        assert!(w.died(a).is_none());
        w.events((0, 1), 2.0, &[], &[ev(120, SimEvent::NpcFx { id: a, fx: "die".into(), step: 0 })]);
        assert_eq!(w.died(a), Some(2.0));
        // a seek forgets it
        w.events((1, 1), 0.0, &[], &[]);
        assert!(w.died(a).is_none());
    }

    #[test]
    fn a_jump_keeps_the_deaths_the_state_carries() {
        let a = NpcId { index: 1, gen: 0 };
        let mut w = DeathWatch::default();
        w.events((1, 1), 9.0, &[], &[]);
        w.replay((1, 1), &[ev(120, SimEvent::NpcFx { id: a, fx: "die".into(), step: 0 })]);
        w.note(a, ModelKey::Npc(1), None, GVec2::new(0.0, 0.0), 0.0, 0.0);
        assert_eq!(w.died(a), Some(2.0), "dead on arrival, from the instant it died");
        // the same state seen again does not bring it back after a later seek
        w.events((2, 1), 0.0, &[], &[]);
        w.replay((2, 1), &[]);
        w.note(a, ModelKey::Npc(1), None, GVec2::new(0.0, 0.0), 0.0, 0.0);
        assert!(w.died(a).is_none());
    }
}

/// A removed NPC still shown: its death plays on this root until `until`.
#[derive(Clone, Copy, Debug)]
pub struct Ghost {
    pub pos: GVec2,
    pub face: f64,
    pub died: f64,
    pub until: f64,
    /// (seek epoch, phase) it was made in: a seek or a phase change removes it
    pub epoch: (u32, u8),
}

#[derive(Resource, Default)]
pub struct DeathWatch {
    memo: BTreeMap<NpcId, Memo>,
    epoch: Option<(u32, u8)>,
    /// deaths the state handed over after a jump carries (phase tick, linger s), applied when the NPC is first noted
    deaths: BTreeMap<NpcId, (f64, f64)>,
    replayed: Option<(u32, u8)>,
}

/// `XIVSIM_ANIM_KILL` (see [`DeathWatch::events`]): (npc key, phase seconds, linger seconds).
fn test_kill() -> Option<(String, f64, f64)> {
    static HOOK: std::sync::OnceLock<Option<(String, f64, f64)>> = std::sync::OnceLock::new();
    HOOK.get_or_init(|| {
        let v = std::env::var("XIVSIM_ANIM_KILL").ok()?;
        let (key, rest) = v.split_once('@')?;
        let (at, linger) = rest.split_once('+').unwrap_or((rest, "0"));
        Some((key.to_string(), at.parse().ok()?, linger.parse().unwrap_or(0.0)))
    })
    .clone()
}

/// What a frame's events did to the watched NPCs.
pub struct Removed {
    pub memo: Memo,
    /// phase time of the removal
    pub at: f64,
}

impl DeathWatch {
    /// Phase time at which the NPC died, when it did.
    pub fn died(&self, id: NpcId) -> Option<f64> {
        self.memo.get(&id)?.died
    }

    /// Records where the view shows an NPC this frame.
    #[allow(clippy::too_many_arguments)]
    pub fn note(&mut self, id: NpcId, key: ModelKey, index: Option<&super::index::GameIndex>, pos: GVec2, y: f64, face: f64) {
        // Model metadata depends on the appearance, not the changing pose.
        let model_id = |k: &ModelKey| index.and_then(|ix| k.npc_oid().and_then(|oid| ix.model_id(oid)));
        let m = self.memo.entry(id).or_insert_with(|| Memo {
            key: key.clone(), model_id: model_id(&key), pos, y, face, died: None, linger: 0.0,
        });
        if m.key != key {
            m.model_id = model_id(&key);
            m.key = key;
        }
        m.pos = pos;
        m.y = y;
        m.face = face;
        if let Some((died, linger)) = self.deaths.remove(&id) {
            m.died.get_or_insert(died);
            m.linger = linger;
        }
    }

    /// After a seek or phase change (a new `epoch`), the deaths of the phase so far that the state handed over carries
    /// (`WorldView::recent_actions`): the NPCs that died before the jump are dead on arrival, as when played through.
    pub fn replay(&mut self, epoch: (u32, u8), events: &[xivsim_sim_core::StampedEvent]) {
        if self.replayed == Some(epoch) {
            return;
        }
        self.replayed = Some(epoch);
        self.deaths.clear();
        for ev in events {
            if let SimEvent::NpcFx { id, fx, step } = &ev.ev {
                if fx == "die" {
                    self.deaths.entry(*id).or_insert((ev.phase_tick as f64 / 60.0, *step as f64 / 60.0));
                }
            }
        }
    }

    /// Applies the frame's events: deaths are recorded, removals of NPCs that died are returned (their memo goes).
    /// A seek or phase change (a new `epoch`) forgets everything: deaths seen before are not replayed.
    pub fn events(&mut self, epoch: (u32, u8), now: f64, npcs: &[NpcView], events: &[xivsim_sim_core::StampedEvent]) -> Vec<(NpcId, Removed)> {
        if self.epoch != Some(epoch) {
            self.epoch = Some(epoch);
            self.memo.clear();
        }
        // verification hook (spectate runs where no script kills an NPC): `XIVSIM_ANIM_KILL=<npc key>@<phase s>[+<linger s>]`
        // marks the NPC dead at that phase time exactly as an `NpcFx die` would; it changes nothing in the sim
        if let Some((key, at, linger)) = test_kill() {
            for n in npcs.iter().filter(|n| n.key == key) {
                if let Some(m) = self.memo.get_mut(&n.id) {
                    if m.died.is_none() && now >= at {
                        m.died = Some(at);
                        m.linger = linger;
                        info!("XIVSIM_ANIM_PLAY test hook: {key} dies at phase t={at:.2} (linger {linger:.1} s)");
                    }
                }
            }
        }
        let mut out = Vec::new();
        for ev in events {
            match &ev.ev {
                SimEvent::NpcFx { id, fx, step } if fx == "die" => {
                    if let Some(m) = self.memo.get_mut(id) {
                        m.died.get_or_insert(ev.phase_tick as f64 / 60.0);
                        m.linger = *step as f64 / 60.0;
                    }
                }
                SimEvent::NpcRemoved { id } => {
                    if let Some(memo) = self.memo.remove(id) {
                        if memo.died.is_some() {
                            out.push((*id, Removed { memo, at: ev.phase_tick as f64 / 60.0 }));
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }
}
