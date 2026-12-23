//! NPCs (bosses, adds, helpers), casts, effects, tethers, markers (01 §5.3, §9; 02 §5.4-5.5).

use crate::defs::{NpcDef, RunDefs};
use crate::event::{NpcLook, SimEvent};
use crate::geom::{bearing_of, fposmod, YALM};
use crate::sim::SimError;
use crate::types::{keys, EntityRef, GameRef, GameSheet, NpcId, Slot, Text, TextArg, Vec2};
use crate::world::{CastState, Ease, Follow, Headmarker, Npc, NpcSlot, Tether, TimerAction, Tween, TweenKind, World};

/// `NPC_SPEED_Y = 6.0` (SEQ:248), yalms/s.
pub const NPC_SPEED: f64 = 6.0;
/// `face_point` guard: `distance_squared > 0.0001` sim units² (NPC:538), in yalms².
pub const FACE_POINT_EPS2: f64 = 0.0001 / (YALM * YALM);
/// Default NPC bearing (NPC:19, SPEC §2).
pub const NPC_DEFAULT_FACE: f64 = 180.0;

/// Options of `spawn_npc` (02 §5.4).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpawnOpts {
    /// computed OID (e.g. `OID_WORMHOLE + step`, P3:1832)
    pub oid: Option<u32>,
    pub name_id: Option<u32>,
    /// the NPC wears the model of this seat (P4:1043-1046)
    pub body_of: Option<Slot>,
}

impl World {
    /// Display name of an NPC definition: the pack key when given, else the game name by `name_id` (06 §6.3).
    fn npc_name(def: &NpcDef, name_id: u32) -> Text {
        match (&def.name, name_id) {
            (Some(k), _) => Text::key(k.clone()),
            (None, id) => Text::with(keys::GAME_NAME, vec![("name", TextArg::Game(GameRef { sheet: GameSheet::BNpcName, id }))]),
        }
    }

    /// `spawn_npc` (SEQ:353-361): creates the NPC, `teleport(pos)` (y = 0), binds `key` (an existing key is
    /// overwritten WITHOUT removing the old NPC, SEQ:359), emits `NpcSpawned`. An empty key = anonymous NPC.
    pub fn spawn_npc(&mut self, defs: &RunDefs, key: &str, def: &str, pos: Vec2, bearing: f64, opts: &SpawnOpts)
        -> Result<NpcId, SimError> {
        let d = match defs.npc_defs.get(def) {
            Some(d) => d.clone(),
            None if def == "helper" => NpcDef::builtin_helper(),
            None => return Err(SimError::unknown("npc definition", def)),
        };
        let id = self.spawn_npc_from(&d, key, def, pos, bearing, opts);
        // R8: the curve declared for this definition, if any
        let phase_id = defs.phases.get(self.clock.phase as usize).map(|p| p.id.as_str());
        if let Some(c) = defs.hp_curves.iter().find(|c| {
            c.npc.as_deref() == Some(def)
                && c.phase.as_deref().map_or(true, |p| Some(p) == phase_id)
                && c.npc_key.as_deref().map_or(true, |k| k == key)
        }) {
            let ck = c.key.clone();
            self.set_hp_curve(defs, id, &ck, Vec::new())?;
        }
        Ok(id)
    }

    /// R8: attaches an "expected HP" curve to an NPC (resolving its checkpoints in phase ticks of the current phase);
    /// `args` are given to the fail texts of its requirements.
    pub fn set_hp_curve(&mut self, defs: &RunDefs, id: NpcId, key: &str, args: Vec<(String, TextArg)>)
        -> Result<(), SimError> {
        let c = defs.hp_curves.iter().find(|c| c.key == key).ok_or_else(|| SimError::unknown("hp curve", key))?;
        let now = self.clock.phase_tick;
        let entries = defs.phases.get(self.clock.phase as usize).map(|p| p.entries.as_slice()).unwrap_or(&[]);
        let mut points = Vec::new();
        for p in &c.points {
            let tick = match &p.at {
                crate::defs::HpAt::T(t) => (t * crate::TICK_HZ as f64).round().max(0.0) as u64,
                crate::defs::HpAt::Spawn => now,
                crate::defs::HpAt::Entry { call, n, offset } => {
                    let e = entries.iter().filter(|e| &e.call == call).nth((*n).max(1) as usize - 1)
                        .ok_or_else(|| SimError::unknown("hp checkpoint entry", call))?;
                    (e.fire_tick as f64 + offset * crate::TICK_HZ as f64).round().max(0.0) as u64
                }
                crate::defs::HpAt::PhaseEnd => {
                    entries.iter().map(|e| e.fire_tick).max().unwrap_or(0) + (crate::TICK_HZ / 2) as u64
                }
            };
            points.push((tick, p.hp));
        }
        points.sort_by_key(|x| x.0);
        let next = points.iter().take_while(|x| x.0 < now).count();
        let hp = crate::world::NpcHp {
            curve: key.to_string(),
            points,
            max_hp: c.max_hp,
            next,
            require: c.require.iter().map(|r| (r.when, r.at_most, r.fail.clone())).collect(),
            args,
        };
        if let Some(n) = self.npc_mut(id) {
            n.hp = Some(hp);
        }
        Ok(())
    }

    /// R8: HP % of an NPC now (None: no curve).
    pub fn hp_pct(&self, id: NpcId) -> Option<f64> {
        let now = self.clock.phase_tick;
        self.npc(id).and_then(|n| n.hp.as_ref()).map(|h| h.pct_at(now))
    }

    /// Redirect an existing HP bar from its current value. Only a change of
    /// damage rate needs a new segment, including for network spectators.
    pub fn hp_to(&mut self, id: NpcId, pct: f64, seconds: f64) -> Result<(), SimError> {
        let now = self.clock.phase_tick;
        if !(0.0..=100.0).contains(&pct) || !seconds.is_finite() || seconds < 0.0 {
            return Err(SimError::unknown("HP transition", &format!("{pct}% in {seconds}s")));
        }
        let end = now.saturating_add((seconds * crate::TICK_HZ as f64).round() as u64);
        let h = self.npc_mut(id).and_then(|n| n.hp.as_mut())
            .ok_or_else(|| SimError::unknown("HP bar for NPC", &format!("{id:?}")))?;
        let from = h.pct_at(now);
        h.points.clear();
        if end > now {
            h.points.push((now, from));
        }
        h.next = h.points.len();
        h.points.push((end, pct));
        Ok(())
    }

    /// R8, step 5: each checkpoint reached is journaled (`HpCheckpoint`, journal `hp`).
    pub(crate) fn update_hp(&mut self) {
        let now = self.clock.phase_tick;
        let mut out = Vec::new();
        for i in 0..self.npcs.len() {
            let gen = self.npcs[i].gen;
            let Some(n) = self.npcs[i].npc.as_mut() else { continue };
            let Some(h) = n.hp.as_mut() else { continue };
            while h.next < h.points.len() && h.points[h.next].0 <= now {
                out.push((NpcId { index: i as u32, gen }, h.points[h.next].1));
                h.next += 1;
            }
        }
        for (id, pct) in out {
            self.emit(SimEvent::HpCheckpoint { id, pct });
        }
    }

    /// R8 follow-up: the HP gap requirements (hp.toml `[[gap]]`), checked on the tick of each timeline entry they name
    /// (the clock advances one phase tick per tick, so the equality is met exactly once per entry).
    pub(crate) fn check_hp_gaps(&mut self, defs: &RunDefs) {
        if defs.hp_gaps.is_empty() {
            return;
        }
        let now = self.clock.phase_tick;
        let Some(phase) = defs.phases.get(self.clock.phase as usize) else { return };
        let mut fails = Vec::new();
        for g in &defs.hp_gaps {
            let due = phase.entries.iter().any(|e| {
                e.call == g.entry
                    && (e.fire_tick as f64 + g.offset * crate::TICK_HZ as f64).round().max(0.0) as u64 == now
            });
            if !due {
                continue;
            }
            let pct_of = |key: &str| {
                self.npcs.iter().filter_map(|s| s.npc.as_ref()).find_map(|n| {
                    n.hp.as_ref().filter(|h| h.curve == key).map(|h| h.pct_at(now))
                })
            };
            let (Some(a), Some(b)) = (pct_of(&g.a), pct_of(&g.b)) else { continue };
            let gap = (a - b).abs();
            if gap > g.at_most + 1e-9 {
                fails.push(Text::with(
                    g.fail.clone(),
                    vec![
                        ("gap", TextArg::Num { value: gap, decimals: 1 }),
                        ("a", TextArg::Num { value: a, decimals: 1 }),
                        ("b", TextArg::Num { value: b, decimals: 1 }),
                        ("max", TextArg::Num { value: g.at_most, decimals: 1 }),
                    ],
                ));
            }
        }
        for t in fails {
            self.fail(t);
        }
    }

    /// R8: the `Remove` requirements of an NPC's curve, checked as it leaves.
    fn check_hp_on_remove(&mut self, id: NpcId) {
        let now = self.clock.phase_tick;
        let Some(h) = self.npc(id).and_then(|n| n.hp.clone()) else { return };
        let pct = h.pct_at(now);
        for (when, at_most, fail) in &h.require {
            if *when == crate::defs::HpWhen::Remove && pct > *at_most {
                let mut args: Vec<(&str, TextArg)> = h.args.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
                args.push(("hp", TextArg::Num { value: pct, decimals: 1 }));
                self.fail(Text::with(fail.clone(), args));
            }
        }
    }

    pub(crate) fn spawn_npc_from(&mut self, d: &NpcDef, key: &str, def: &str, pos: Vec2, bearing: f64, opts: &SpawnOpts)
        -> NpcId {
        let oid = opts.oid.unwrap_or(d.oid);
        let name_id = opts.name_id.unwrap_or(d.name_id);
        let n = self.oid_spawns.entry(oid).or_insert(0);
        let journal_id = format!("{:X}#{}", oid, *n);
        *n += 1;
        let id = NpcId { index: self.npcs.len() as u32, gen: 0 };
        let npc = Npc {
            key: key.to_string(),
            def: def.to_string(),
            oid,
            name_id,
            journal_id: journal_id.clone(),
            pos,
            y: 0.0,
            face: bearing,
            hitbox: d.hitbox,
            visible: d.visible,
            targetable: d.targetable,
            label: None,
            label_tag: None,
            follow: None,
            aggro: None,
            stationary: false,
            hp: None,
            facing_locked: false,
            statuses: Vec::new(),
            cast: None,
            body_of: opts.body_of,
            tint: None,
            owner: self.owner(),
        };
        self.npcs.push(NpcSlot { gen: 0, npc: Some(npc), journal_id });
        if !key.is_empty() {
            self.npc_keys.insert(key.to_string(), id);
        }
        self.emit(SimEvent::NpcSpawned {
            id,
            oid,
            name_id,
            name: Self::npc_name(d, name_id),
            hitbox: d.hitbox,
            visible: d.visible,
            targetable: d.targetable,
            pos,
            y: 0.0,
            face: bearing,
        });
        if let Some(slot) = opts.body_of {
            self.emit(SimEvent::NpcLook { id, look: NpcLook::BodyOf { slot } });
        }
        id
    }

    /// `remove_npc(key)` (SEQ:364-370): no-op for an unknown key; `NpcRemoved`; the NPC leaves the world now.
    pub fn remove_npc(&mut self, key: &str) -> bool {
        let Some(id) = self.npc_keys.remove(key) else { return false };
        if self.npc(id).is_none() {
            return false;
        }
        self.remove_npc_id(id);
        true
    }

    /// Removes an NPC by id (`TeaEvents.despawn` + `queue_free`): `NpcRemoved`, its tweens stop.
    pub fn remove_npc_id(&mut self, id: NpcId) {
        if self.npc(id).is_none() {
            return;
        }
        self.check_hp_on_remove(id);
        self.emit(SimEvent::NpcRemoved { id });
        if let Some(slot) = self.npcs.get_mut(id.index as usize) {
            slot.npc = None;
        }
        self.npc_keys.retain(|_, v| *v != id);
        self.tweens.retain(|t| t.subject != EntityRef::Npc(id));
    }

    /// Changes the script key of a live NPC (`NpcRekeyed`); an existing `new` key is an error (02 §5.4).
    pub fn rename_npc(&mut self, old: &str, new: &str) -> Result<(), SimError> {
        if self.npc_id(new).is_some() {
            return Err(SimError::unknown("free npc key (already used)", new));
        }
        let id = self.npc_id(old).ok_or_else(|| SimError::unknown("npc", old))?;
        self.npc_keys.remove(old);
        self.npc_keys.insert(new.to_string(), id);
        if let Some(n) = self.npc_mut(id) {
            n.key = new.to_string();
        }
        self.emit(SimEvent::NpcRekeyed { id, key: new.to_string() });
        Ok(())
    }

    pub fn set_name_id(&mut self, id: NpcId, name_id: u32) {
        if let Some(n) = self.npc_mut(id) {
            n.name_id = name_id;
            self.emit(SimEvent::NpcNameId { id, name_id });
        }
    }

    pub fn npc_fx(&mut self, id: NpcId, fx: &str, step: u32) {
        if self.npc(id).is_some() {
            self.emit(SimEvent::NpcFx { id, fx: fx.to_string(), step });
        }
    }

    pub fn npc_tint(&mut self, id: NpcId, color: &str, secs: f64) {
        if let Some(n) = self.npc_mut(id) {
            n.tint = Some(color.to_string());
            self.emit(SimEvent::NpcLook { id, look: NpcLook::Tint { color: color.to_string(), secs } });
        }
    }

    pub fn npc_rim(&mut self, id: NpcId, color: &str) {
        if self.npc(id).is_some() {
            self.emit(SimEvent::NpcLook { id, look: NpcLook::Rim { color: color.to_string() } });
        }
    }

    /// `npc_goto(key, pos)` (SEQ:677-681): no-op for an unknown key; linear tween of `max(dist / 6, 0.05)` s.
    pub fn npc_goto(&mut self, key: &str, pos: Vec2) {
        let Some(id) = self.npc_id(key) else { return };
        let from = self.npc(id).map(|n| n.pos).unwrap_or(pos);
        let secs = (from.distance(pos) / NPC_SPEED).max(0.05);
        self.npc_move(id, pos, secs);
    }

    /// `TeaNpc.move_to(pos, duration)` (NPC:521-525): replaces the running move tween; ends at y = 0. `from` is
    /// captured at the first step (step 1 of the next tick, 01 §14.5).
    pub fn npc_move(&mut self, id: NpcId, pos: Vec2, secs: f64) {
        if self.npc(id).is_none() {
            return;
        }
        let subject = EntityRef::Npc(id);
        self.tweens.retain(|t| !(t.subject == subject && t.kind == TweenKind::NpcMove));
        let seq = self.next_seq();
        let owner = self.owner();
        self.tweens.push(Tween {
            seq,
            subject,
            from: None,
            to: pos,
            to_y: Some(0.0),
            duration_s: secs,
            elapsed_ticks: 0,
            ease: Ease::Linear,
            owner,
            kind: TweenKind::NpcMove,
            on_done: None,
            from_y: None,
        });
    }

    /// `TeaNpc.teleport` (NPC:515-518): kills the move tween, y = 0.
    pub fn teleport_npc(&mut self, id: NpcId, pos: Vec2) {
        let subject = EntityRef::Npc(id);
        self.tweens.retain(|t| !(t.subject == subject && t.kind == TweenKind::NpcMove));
        let mut moved = false;
        if let Some(n) = self.npc_mut(id) {
            n.pos = pos;
            n.y = 0.0;
            moved = true;
        }
        if moved {
            self.emit(SimEvent::NpcTeleported { id, pos });
        }
    }

    /// `npc.global_position += v3((target - npc.pos2()).normalized() * step)` (P3:1009): one step of a script-driven
    /// chase in Godot float32 arithmetic ([`crate::geom::step_toward_f32`]); the move tween, if any, is kept (no
    /// teleport). `step` in yalms.
    pub fn npc_step_toward(&mut self, id: NpcId, target: Vec2, step: f64) {
        if let Some(n) = self.npc_mut(id) {
            n.pos = crate::geom::step_toward_f32(n.pos, target, step);
        }
    }

    /// `set_bearing` (NPC:528-535): `fposmod(deg, 360)`.
    pub fn set_npc_bearing(&mut self, id: NpcId, deg: f64) {
        if let Some(n) = self.npc_mut(id) {
            n.face = fposmod(deg, 360.0);
        }
    }

    /// `face_point` (NPC:537-539): only when the point is not on the NPC.
    pub fn npc_face_point(&mut self, id: NpcId, target: Vec2) {
        if let Some(n) = self.npc_mut(id) {
            if target.distance_squared(n.pos) > FACE_POINT_EPS2 {
                n.face = fposmod(bearing_of(target - n.pos), 360.0);
            }
        }
    }

    /// `follow(npc, role, dist)` (SEQ:252-253).
    pub fn follow(&mut self, id: NpcId, slot: Slot, dist: f64) {
        if let Some(n) = self.npc_mut(id) {
            n.follow = Some(Follow { slot, dist });
        }
    }

    pub fn stop_follow(&mut self, id: NpcId) {
        if let Some(n) = self.npc_mut(id) {
            n.follow = None;
        }
    }

    pub fn lock_facing(&mut self, id: NpcId, locked: bool) {
        if let Some(n) = self.npc_mut(id) {
            n.facing_locked = locked;
        }
    }

    pub fn set_label(&mut self, id: NpcId, text: Option<Text>, tag: Option<String>) {
        if let Some(n) = self.npc_mut(id) {
            n.label = text;
            n.label_tag = tag;
        }
    }

    pub fn set_visible(&mut self, id: NpcId, visible: bool) {
        let mut changed = None;
        if let Some(n) = self.npc_mut(id) {
            if n.visible != visible {
                n.visible = visible;
                changed = Some(n.targetable);
            }
        }
        if let Some(targetable) = changed {
            self.emit(SimEvent::NpcState { id, visible, targetable });
        }
    }

    pub fn set_targetable(&mut self, id: NpcId, targetable: bool) {
        let mut changed = None;
        if let Some(n) = self.npc_mut(id) {
            if n.targetable != targetable {
                n.targetable = targetable;
                changed = Some(n.visible);
            }
        }
        if let Some(visible) = changed {
            self.emit(SimEvent::NpcState { id, visible, targetable });
        }
    }

    /// Step 5.1: NPC followers (SEQ:267-280), in spawn order (each follower only moves itself).
    pub(crate) fn update_followers(&mut self) {
        let dt = crate::DT;
        for i in 0..self.npcs.len() {
            let Some(npc) = self.npcs[i].npc.as_ref() else { continue };
            let Some(f) = npc.follow else { continue };
            if npc.aggro.is_some() {
                continue; // the aggro chase (update_aggro_chase) moves it
            }
            let target = self.players[f.slot.index()].pos;
            let npc = self.npcs[i].npc.as_mut().expect("checked above");
            let here = npc.pos;
            let d = here.distance(target);
            // `d > want + 0.2` sim units (SEQ:276)
            if d > f.dist + 0.2 / YALM {
                let step = (d - f.dist).min(NPC_SPEED * dt);
                npc.pos = here + (target - here).normalized() * step;
            }
            if !npc.facing_locked && target.distance_squared(npc.pos) > FACE_POINT_EPS2 {
                npc.face = fposmod(bearing_of(target - npc.pos), 360.0);
            }
        }
    }

    /// Sets (or clears) who holds an NPC's aggro and reports it (`AggroChanged`, journal `aggro`) when it changes.
    /// The single primitive behind `set_aggro` / `clear_aggro` of the scripts; a Provoke action of a player will call it
    /// with the provoking seat (user ruling 2026-12-02, R6: not implemented yet).
    pub fn set_aggro(&mut self, id: NpcId, holder: Option<Slot>) {
        let Some(n) = self.npc_mut(id) else { return };
        if n.aggro == holder {
            return;
        }
        n.aggro = holder;
        self.emit(SimEvent::AggroChanged { id, holder });
    }

    /// `set_stationary`: the NPC keeps its aggro holder but does not walk to it.
    pub fn set_stationary(&mut self, id: NpcId, on: bool) {
        if let Some(n) = self.npc_mut(id) {
            n.stationary = on;
        }
    }

    /// Step 5.1b: every NPC with an aggro holder walks to it at `defs.aggro.speed` and stops at
    /// `npc hitbox + player hitbox + melee_gap` (centre to centre, it never backs off). While casting it neither
    /// walks nor turns automatically. Outside casts, a scripted move, `stationary` or a dead holder prevent walking.
    /// It turns to its holder unless its facing is locked (as `follow` did, SEQ:267-280).
    /// Replaces `follow` for that NPC (an NPC with a holder ignores its `follow`).
    pub(crate) fn update_aggro_chase(&mut self, defs: &RunDefs) {
        let dt = crate::DT;
        let now = self.clock.phase_tick;
        for i in 0..self.npcs.len() {
            let Some(npc) = self.npcs[i].npc.as_ref() else { continue };
            let Some(slot) = npc.aggro else { continue };
            if npc.cast.as_ref().is_some_and(|c| {
                now < c.start_tick + (c.cast_s * crate::TICK_HZ as f64).round() as u64
            }) {
                continue;
            }
            let id = NpcId { index: i as u32, gen: self.npcs[i].gen };
            let target = self.players[slot.index()].pos;
            let holder_dead = self.players[slot.index()].dead;
            let scripted = self.tweens.iter().any(|t| t.subject == EntityRef::Npc(id) && t.kind == TweenKind::NpcMove);
            let walks = !(scripted || npc.stationary || holder_dead);
            let stop = npc.hitbox + defs.player_hitbox + defs.aggro.melee_gap;
            let npc = self.npcs[i].npc.as_mut().expect("checked above");
            let here = npc.pos;
            let d = here.distance(target);
            if walks && d > stop {
                let step = (d - stop).min(defs.aggro.speed * dt);
                npc.pos = here + (target - here).normalized() * step;
            }
            if !npc.facing_locked && target.distance_squared(npc.pos) > FACE_POINT_EPS2 {
                npc.face = fposmod(bearing_of(target - npc.pos), 360.0);
            }
        }
    }

    // --- casts and effects -------------------------------------------------------------------------------------------

    /// `cast` (SEQ:374-378): ALWAYS emits `CastStarted`; sets the cast state of an NPC source (HUD cast bar).
    pub fn cast(&mut self, src: EntityRef, aid: u32, cast_s: f64, target: Option<EntityRef>, bar: bool) {
        self.emit(SimEvent::CastStarted { src, aid, cast_s, tgt: target });
        let start_tick = self.clock.phase_tick;
        if let EntityRef::Npc(id) = src {
            if let Some(n) = self.npc_mut(id) {
                n.cast = Some(CastState { aid, start_tick, cast_s, target, bar });
            }
        }
    }

    /// `effect` (SEQ:381-382). `pos = None` is written `[100.0, 100.0]` in the journal (SEQ:381 `Vector2.ZERO`).
    pub fn effect(&mut self, src: EntityRef, aid: u32, targets: Vec<EntityRef>, pos: Option<Vec2>) {
        self.emit(SimEvent::ActionEffect { src, aid, targets, pos });
    }

    /// `helper_cast` (SEQ:389-401): invisible helper at `pos` -> `NpcSpawned`, `CastStarted`; after `cast_s`:
    /// `ActionEffect { pos }`, `NpcRemoved`.
    pub fn helper_cast(&mut self, defs: &RunDefs, pos: Vec2, aid: u32, cast_s: f64) -> NpcId {
        let def = defs.npc_defs.get("helper").cloned().unwrap_or_else(NpcDef::builtin_helper);
        let id = self.spawn_npc_from(&def, "", "helper", pos, super::npc::NPC_DEFAULT_FACE, &SpawnOpts::default());
        // A helper still owns an omen. Keep the cast in snapshots for FX,
        // including clients joining mid-cast, without showing a cast bar.
        self.cast(EntityRef::Npc(id), aid, cast_s, None, false);
        self.add_timer(cast_s, TimerAction::HelperCastEnd { npc: id, aid, pos });
        id
    }

    pub(crate) fn helper_cast_end(&mut self, npc: NpcId, aid: u32, pos: Vec2) {
        if self.npc(npc).is_some() {
            self.effect(EntityRef::Npc(npc), aid, Vec::new(), Some(pos));
            self.remove_npc_id(npc);
        }
    }

    /// `yell` (SEQ:406-407).
    pub fn yell(&mut self, src: EntityRef, text: Text, ago: f64) {
        self.emit(SimEvent::NpcYell { src, text, ago });
    }

    /// Step 6: cast bars end at `start_tick + round(cast_s * 60)` (01 §9), `CastCleared` for clients.
    pub(crate) fn clear_finished_casts(&mut self) {
        let now = self.clock.phase_tick;
        let mut cleared = Vec::new();
        for (i, slot) in self.npcs.iter_mut().enumerate() {
            if let Some(n) = slot.npc.as_mut() {
                if let Some(c) = &n.cast {
                    if now >= c.start_tick + (c.cast_s * crate::TICK_HZ as f64).round() as u64 {
                        n.cast = None;
                        cleared.push(NpcId { index: i as u32, gen: slot.gen });
                    }
                }
            }
        }
        for id in cleared {
            self.emit(SimEvent::CastCleared { src: EntityRef::Npc(id) });
        }
    }

    // --- tethers, markers, vfx ---------------------------------------------------------------------------------------

    /// `tether` (02 §5.5): visual tether + `TetherCreated`.
    pub fn tether(&mut self, src: EntityRef, tgt: EntityRef, tether: u32) {
        let owner = self.owner();
        self.tethers.push(Tether { src, tgt, tether, owner });
        self.emit(SimEvent::TetherCreated { src, tgt, tether });
    }

    /// Removes the FIRST tether of `src` (tether_controller.gd:49-50), optionally the one to `tgt`; always emits
    /// `TetherRemoved` (01 §20).
    pub fn untether(&mut self, src: EntityRef, tgt: Option<EntityRef>) -> bool {
        let Some(i) = self.tethers.iter().position(|t| t.src == src && tgt.is_none_or(|g| t.tgt == g)) else {
            return false;
        };
        let t = self.tethers.remove(i);
        self.emit(SimEvent::TetherRemoved { src: t.src, tgt: Some(t.tgt) });
        true
    }

    /// `TeaEvents.tether_removed.emit(src, tgt)` alone: the event, no change to the tethers (P4:1227, P4:1233,
    /// P4:1585 emit it apart from `tether_controller.remove_tether`, sometimes with a null target or for a tether the
    /// controller no longer holds). `tgt = None` = a null target.
    pub fn tether_removed_event(&mut self, src: EntityRef, tgt: Option<EntityRef>) {
        self.emit(SimEvent::TetherRemoved { src, tgt });
    }

    /// Removes the FIRST tether of `src` (optionally the one to `tgt`) WITHOUT `TetherRemoved`: a script that calls
    /// `tether_controller.remove_tether` and emits no `TeaEvents.tether_removed` (P3:868-872 `robots_leave`).
    pub fn untether_silently(&mut self, src: EntityRef, tgt: Option<EntityRef>) -> bool {
        let Some(i) = self.tethers.iter().position(|t| t.src == src && tgt.is_none_or(|g| t.tgt == g)) else {
            return false;
        };
        self.tethers.remove(i);
        true
    }

    pub fn untether_all(&mut self) {
        let all = std::mem::take(&mut self.tethers);
        for t in all {
            self.emit(SimEvent::TetherRemoved { src: t.src, tgt: Some(t.tgt) });
        }
    }

    /// Game headmarker (`Headmarker` event, ids of the game).
    pub fn headmarker(&mut self, tgt: EntityRef, icon: u32) {
        let owner = self.owner();
        let tick = self.clock.run_tick;
        self.headmarkers.push(Headmarker { tgt, icon: Some(icon), marker: None, owner, tick });
        self.emit(SimEvent::Headmarker { tgt, icon });
    }

    /// Removes a game headmarker (the game has no event for it).
    pub fn clear_headmarker(&mut self, tgt: EntityRef, icon: u32) {
        if let Some(i) = self.headmarkers.iter().position(|h| h.tgt == tgt && h.icon == Some(icon)) {
            self.headmarkers.remove(i);
        }
    }

    /// Visual-only marker without game id (`lockon_controller.*`): no event.
    pub fn marker(&mut self, tgt: EntityRef, key: &str) {
        let owner = self.owner();
        let tick = self.clock.run_tick;
        self.headmarkers.push(Headmarker { tgt, icon: None, marker: Some(key.to_string()), owner, tick });
    }

    pub fn clear_marker(&mut self, tgt: EntityRef, key: &str) {
        if let Some(i) = self.headmarkers.iter().position(|h| h.tgt == tgt && h.marker.as_deref() == Some(key)) {
            self.headmarkers.remove(i);
        }
    }

    pub fn vfx(&mut self, tgt: EntityRef, path: &str) {
        self.vfx_log.retain(|v| !(v.tgt == tgt && v.path == path));
        let (tick, owner) = (self.clock.run_tick, self.owner());
        self.vfx_log.push(crate::world::VfxRecord { tgt, path: path.to_string(), tick, owner });
        self.emit(SimEvent::VfxSpawned { tgt, path: path.to_string() });
    }

    pub fn director_update(&mut self, category: u32) {
        self.emit(SimEvent::DirectorUpdate { category });
    }
}
