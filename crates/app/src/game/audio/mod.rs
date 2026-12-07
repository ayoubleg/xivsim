//! Sound effects of the fight (docs/tech/audio.md): played when an audio pack (`packs/<combat>-audio`, next to the
//! combat pack) is present, silent otherwise (no message, no device opened, no work). Purely client side: the sim never
//! knows; nothing here touches it.
//!
//! Two lanes feed the same queue, both read from the effect layer (`game::fx`), which hands over requests through [`Tap`]:
//! - the `C063` entries of an action's timelines (`tmb_start` at the start of the cast, `tmb_end` / `tmb_hit` at the
//!   action's effect event), each at its own frame of the timeline (30 per second, from the event);
//! - the AVFX emitters that carry a sound (`SdNm` / `SdNo`), at the frame their emitter starts (the scheduler item's
//!   start plus the timeline item's start, read from the effect file); an emitter no scheduler item starts is not played.
//!
//! Rules that are the engine's, not the game's (each also written where it applies, and in docs/tech/audio.md):
//! - a `C063` names no sound number: sound 0 of its file; several tracks: the first one; kind 0x0C: the first pair; no loop
//!   (`bank.rs`);
//! - the attenuation is rodio's spatial law (`out.rs`): full volume within 10 yalms of the listener (the followed player, or
//!   the camera when nobody is followed), then `1 / d^2`, with a left / right balance from the camera's right-hand side;
//!   only mono entries are spatial, stereo ones play flat;
//! - a sound starts where its owner stands at that moment (the action's caster, or its target for a hit timeline) and
//!   stays there; an effect's sounds start where the effect was started;
//! - an effect that is killed (phase change, rewind, its mechanic ended) stops its sounds; a seek / rewind, a phase change
//!   and the end of the run stop everything and clear what is waiting; a pause pauses the voices; at a speed other than 1
//!   nothing new starts;
//! - a sound whose time passed by more than half a second (a seek, a file still decoding) is dropped, not played late;
//! - at most [`MAX_VOICES`] play together, the oldest stops first.
//!
//! `XIVSIM_AUDIO` (debug level, `RUST_LOG=...xivsim_app::game::audio=debug`) lists every sound started or dropped.
//! `XIVSIM_AUDIO_DEVICE=0` keeps the output closed (the journal still runs: checks without sound).

mod bank;
mod out;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use bevy::prelude::*;
use xivsim_sim_core::view::WorldView;
use xivsim_sim_core::EntityRef;
use xivsim_xivformats::avfx::AvfxFile;

use super::control::{GameCamera, Rig};
use super::fx::FxState;
use super::{Opts, Shown, Static};
use crate::ui::settings::UiSettings;
use bank::{Bank, Slot};
use out::{Out, Voice, Where, EAR_YALMS};

/// Voices at the same time; past it the oldest stops (an engine choice).
pub const MAX_VOICES: usize = 48;
/// A sound due this long ago (60 Hz ticks) is dropped instead of played late.
const LATE_TICKS: f64 = 30.0;
/// A seek is a jump of more than this many ticks, as in the effect layer.
const SEEK_TICKS: f64 = 90.0;
/// Backward steps of the shown tick under this are the play clock settling, not a rewind.
const BACK_DRIFT_TICKS: f64 = 1.0;
/// TMB frames per second: 2 sim ticks each.
const TICKS_PER_FRAME: f64 = 2.0;
/// Height above the feet a sound comes from, yalms (an engine choice).
const EMIT_HEIGHT: f32 = 1.0;

static ARMED: AtomicBool = AtomicBool::new(false);
static KILLED: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// The effect layer tells the audio that it killed an effect (its sounds stop with it).
pub fn note_kill(id: u64) {
    if ARMED.load(Ordering::Relaxed) {
        if let Ok(mut k) = KILLED.lock() {
            k.push(id);
        }
    }
}

/// A request from the effect layer.
pub enum Req {
    /// An AVFX effect started: its emitters' start frames (the audio picks those that carry a sound)
    Effect { id: u64, path: String, at: f64, pos: [f32; 3], starts: Vec<(usize, f64)> },
    /// An action timeline plays: its `C063` entries at their frames
    Timeline { tmb: String, label: &'static str, aid: u32, at: f64, who: Option<EntityRef> },
}

/// What the effect layer fills for the audio, inside `FxState`. Off (and free) until a bank is armed.
#[derive(Default)]
pub struct Tap {
    on: bool,
    avfx: HashSet<String>,
    tmb: HashSet<String>,
    reqs: Vec<Req>,
}

impl Tap {
    pub fn on(&self) -> bool {
        self.on
    }

    /// An AVFX that has emitter sounds started (engine space host position; `at` = phase ticks).
    pub fn effect(&mut self, id: u64, path: &str, file: &AvfxFile, host: [f32; 3], at: f64) {
        if !self.avfx.contains(path) {
            return;
        }
        // engine space has the z axis of Bevy's world flipped (`fx::actors::engine_point`)
        self.reqs.push(Req::Effect { id, path: path.to_string(), at, pos: [host[0], host[1], -host[2]], starts: emitter_starts(file) });
    }

    /// An action timeline plays at `at` (phase ticks) for `who`.
    pub fn timeline(&mut self, tmb: &str, label: &'static str, aid: u32, at: f64, who: Option<EntityRef>) {
        let p = tmb.to_ascii_lowercase().replace('\\', "/");
        if self.tmb.contains(&p) {
            self.reqs.push(Req::Timeline { tmb: p, label, aid, at, who });
        }
    }
}

/// Start frame (30 per second, from the effect's start) of each emitter a scheduler item starts: the item's start plus
/// the start of the timeline item that names the emitter (`EmNo`); the earliest when several do. Emitters started only by
/// a trigger record (a release) are not listed.
pub fn emitter_starts(file: &AvfxFile) -> Vec<(usize, f64)> {
    let mut best: HashMap<usize, f64> = HashMap::new();
    let Some(s) = file.schedulers.first() else { return Vec::new() };
    for it in s.items.iter().filter(|i| i.enabled && i.timeline >= 0) {
        let Some(t) = file.timelines.get(it.timeline as usize) else { continue };
        for ti in t.items.iter().filter(|i| i.enabled && i.emitter >= 0) {
            let start = f64::from(it.start) + f64::from(ti.start);
            best.entry(ti.emitter as usize).and_modify(|b| *b = b.min(start)).or_insert(start);
        }
    }
    let mut v: Vec<_> = best.into_iter().collect();
    v.sort_by_key(|(e, _)| *e);
    v
}

#[derive(Clone, Copy)]
enum Src {
    At([f32; 3]),
    Entity(EntityRef),
}

struct Pending {
    /// phase ticks
    due: f64,
    scd: String,
    sound: usize,
    /// for the journal: which index entry this is
    what: String,
    src: Src,
    effect: Option<u64>,
}

struct Live {
    voice: Voice,
    effect: Option<u64>,
    spatial: bool,
    pos: [f32; 3],
}

#[derive(Default)]
struct Stats {
    started: u32,
    dropped_late: u32,
    failed: u32,
    muted_speed: u32,
    /// cost of the system: frames, total and worst microseconds
    frames: u64,
    us_total: u64,
    us_max: u64,
}

/// Everything the audio keeps for the fight: the bank, the output, the voices. Non-send (the output device is).
#[derive(Default)]
pub struct AudioRt {
    tried: bool,
    bank: Option<Bank>,
    out: Option<Out>,
    out_tried: bool,
    pending: Vec<Pending>,
    voices: Vec<Live>,
    last: Option<(f64, u32, u8)>,
    paused: bool,
    stats: Stats,
}

impl AudioRt {
    fn stop_all(&mut self) {
        for v in self.voices.drain(..) {
            v.voice.stop();
        }
        self.pending.clear();
    }
}

/// The fight is over: sounds stop, the bank and the output go.
pub fn reset(world: &mut World) {
    if let Some(mut rt) = world.get_non_send_mut::<AudioRt>() {
        if let Some(b) = &rt.bank {
            debug!(
                "XIVSIM_AUDIO summary: {} sounds started, {} dropped late, {} not played (missing / undecodable), {} held back by the speed; {} KiB of decoded clips kept",
                rt.stats.started,
                rt.stats.dropped_late,
                rt.stats.failed,
                rt.stats.muted_speed,
                b.cache.bytes() / 1024
            );
        }
        rt.stop_all();
        *rt = AudioRt::default();
    }
    ARMED.store(false, Ordering::Relaxed);
    if let Ok(mut k) = KILLED.lock() {
        k.clear();
    }
}

pub fn install(app: &mut App) {
    use crate::shell::FightApp;
    app.insert_non_send(AudioRt::default());
    app.fight_only_update(|| drive.after(super::fx::sync).after(super::control::place_camera));
}

fn entity_pos(v: &WorldView, e: &EntityRef) -> Option<[f32; 3]> {
    let p = match e {
        EntityRef::Player(s) => v.players.iter().find(|p| p.slot == *s).map(|p| (p.pos, p.y)),
        EntityRef::Npc(id) => v.npcs.iter().find(|n| n.id == *id).map(|n| (n.pos, n.y)),
    }?;
    let w = super::shapes::to_world(p.0, p.1);
    Some([w.x, w.y + EMIT_HEIGHT, w.z])
}

/// Loads the audio pack of the fight when there is one (once), and arms the effect layer's tap.
fn load(rt: &mut AudioRt, fx: &mut FxState, st: &Static, opts: &Opts) {
    rt.tried = true;
    #[cfg(not(target_arch = "wasm32"))]
    {
        // mounting the combat pack already looked for the sibling folder `<id>-audio` (`Pack::audio`: None when there is none,
        // without a message; an invalid one was reported there and left out)
        let Some(pack) = st.pack.audio.as_ref() else { return };
        let dir = std::path::Path::new(&opts.0.pack);
        let adir = dir.parent().unwrap_or(dir).join(format!("{}-audio", st.pack.id()));
        let bank = Bank::new(pack, adir.to_string_lossy().into_owned());
        info!("XIVSIM_AUDIO pack {}: {} timelines, {} effects with sound, {} of {} files present", pack.id, bank.tmb.len(), bank.avfx.len(), pack.present.len(), pack.index.file.len());
        fx.snd.avfx = bank.avfx.keys().cloned().collect();
        fx.snd.tmb = bank.tmb.keys().cloned().collect();
        fx.snd.on = true;
        ARMED.store(true, Ordering::Relaxed);
        rt.bank = Some(bank);
    }
    #[cfg(target_arch = "wasm32")]
    {
        // the web has no way to reach an audio pack yet (docs/tech/audio.md, lot 6)
        let _ = (fx, st, opts);
    }
}

#[allow(clippy::too_many_arguments)]
fn drive(
    mut rt: NonSendMut<AudioRt>,
    mut fx: ResMut<FxState>,
    shown: Res<Shown>,
    settings: Option<Res<UiSettings>>,
    rig: Res<Rig>,
    cams: Query<&Transform, With<GameCamera>>,
    st: Option<Res<Static>>,
    opts: Option<Res<Opts>>,
) {
    let rt = &mut *rt;
    // without a bank the system returns at once (and takes no time stamp)
    let t0 = rt.bank.is_some().then(std::time::Instant::now);
    drive_inner(rt, &mut fx, &shown, settings.as_deref(), &rig, &cams, st.as_deref(), opts.as_deref());
    // cost of this system, for the journal (every 600 frames while a bank is loaded)
    if let (true, Some(t0)) = (rt.bank.is_some(), t0) {
        let us = t0.elapsed().as_micros() as u64;
        rt.stats.us_total += us;
        rt.stats.us_max = rt.stats.us_max.max(us);
        rt.stats.frames += 1;
        if rt.stats.frames % 600 == 0 {
            debug!("XIVSIM_AUDIO cost: {} frames, mean {:.1} us, max {} us per frame (voices {}, waiting {})", rt.stats.frames, rt.stats.us_total as f64 / rt.stats.frames as f64, rt.stats.us_max, rt.voices.len(), rt.pending.len());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn drive_inner(
    rt: &mut AudioRt,
    fx: &mut FxState,
    shown: &Shown,
    settings: Option<&UiSettings>,
    rig: &Rig,
    cams: &Query<&Transform, With<GameCamera>>,
    st: Option<&Static>,
    opts: Option<&Opts>,
) {
    if !rt.tried {
        let (Some(st), Some(opts)) = (st, opts) else { return };
        load(rt, fx, st, opts);
    }
    let Some(bank) = rt.bank.as_mut() else { return };
    bank.cache.pump();
    let Some(v) = shown.view.as_ref() else { return };
    let tick = shown.tick;
    let now = v.phase_tick as f64 + tick.fract();

    // --- seeks, phase changes, the end of the run: nothing goes on ------------------------------------------------------
    let mut stop = shown.ended();
    if let Some((last, epoch, phase)) = rt.last {
        let mut dt = tick - last;
        if (-BACK_DRIFT_TICKS..0.0).contains(&dt) {
            dt = 0.0;
        }
        stop |= epoch != shown.seek_epoch || dt < 0.0 || dt > SEEK_TICKS || phase != v.phase;
    }
    rt.last = Some((tick, shown.seek_epoch, v.phase));
    if stop {
        rt.stop_all();
    }
    // effects killed by the effect layer
    let killed: HashSet<u64> = KILLED.lock().map(|mut k| std::mem::take(&mut *k)).unwrap_or_default().into_iter().collect();
    if !killed.is_empty() {
        rt.pending.retain(|p| !p.effect.is_some_and(|e| killed.contains(&e)));
        rt.voices.retain(|l| {
            let gone = l.effect.is_some_and(|e| killed.contains(&e));
            if gone {
                l.voice.stop();
            }
            !gone
        });
    }

    // --- the effect layer's requests -> waiting sounds ----------------------------------------------------------------------
    let reqs = std::mem::take(&mut fx.snd.reqs);
    let enabled = settings.map(|s| s.sound_on && s.sound_volume > 0).unwrap_or(true);
    if shown.ended() || !enabled {
        if !enabled {
            rt.stop_all();
        }
    } else {
        let bank = rt.bank.as_ref().expect("bank");
        let mut add = Vec::new();
        for r in reqs {
            match r {
                Req::Effect { id, path, at, pos, starts } => {
                    let Some(list) = bank.avfx.get(&path) else { continue };
                    for e in list {
                        let Some((_, frame)) = starts.iter().find(|(i, _)| *i == e.index as usize) else {
                            debug!("XIVSIM_AUDIO skip avfx {path} emitter {}: no scheduler item starts it (a trigger-started emitter is not played)", e.index);
                            continue;
                        };
                        if !bank.has_file(&e.scd) {
                            continue;
                        }
                        add.push(Pending {
                            due: at + frame.max(0.0) * TICKS_PER_FRAME,
                            scd: e.scd.clone(),
                            sound: e.sound_no.max(0) as usize,
                            what: format!("avfx {path} emitter {} SdNo {} (LpSt {} LpEd {}, not used)", e.index, e.sound_no, e.lp_st_raw, e.lp_ed_raw),
                            src: Src::At(pos),
                            effect: Some(id),
                        });
                    }
                }
                Req::Timeline { tmb, label, aid, at, who } => {
                    let Some(list) = bank.tmb.get(&tmb) else { continue };
                    for c in list {
                        if !bank.has_file(&c.scd) {
                            continue;
                        }
                        add.push(Pending {
                            due: at + f64::from(c.delay.max(0)) * TICKS_PER_FRAME,
                            scd: c.scd.clone(),
                            // a C063 has no sound number: sound 0 (engine choice)
                            sound: 0,
                            what: format!("tmb {tmb} ({label} of action {aid}) C063 delay {} (sound 0 assumed)", c.delay),
                            src: who.map(Src::Entity).unwrap_or(Src::At([0.0; 3])),
                            effect: None,
                        });
                    }
                }
            }
        }
        // ask for the files at once: the decoding has the delay to finish
        for p in &add {
            let _ = rt.bank.as_mut().expect("bank").cache.get(&p.scd, p.sound);
        }
        rt.pending.extend(add);
    }

    // --- pause, speed --------------------------------------------------------------------------------------------------------
    let (paused, speed_one) = shown.time.as_ref().map(|t| (t.paused, t.speed_num == t.speed_den)).unwrap_or((false, true));
    if paused != rt.paused {
        rt.paused = paused;
        for l in &rt.voices {
            l.voice.pause(paused);
        }
    }

    // --- listener ------------------------------------------------------------------------------------------------------------
    let cam = cams.iter().next();
    let head = rig
        .follow
        .or(shown.seat)
        .and_then(|s| entity_pos(v, &EntityRef::Player(s)))
        .map(|p| Vec3::new(p[0], p[1] + 0.5, p[2]))
        .or_else(|| cam.map(|c| c.translation))
        .unwrap_or(Vec3::ZERO);
    let mut right = cam.map(|c| *c.right()).unwrap_or(Vec3::X);
    right.y = 0.0;
    let right = right.try_normalize().unwrap_or(Vec3::X);
    let ears = |emitter: [f32; 3]| Where { emitter, left: (head - right * EAR_YALMS).to_array(), right: (head + right * EAR_YALMS).to_array() };

    // --- due sounds ----------------------------------------------------------------------------------------------------------
    let volume = settings.map(|s| f32::from(s.sound_volume) / 100.0).unwrap_or(0.7);
    let mut due = Vec::new();
    if !rt.paused {
        let mut waiting = Vec::new();
        for p in std::mem::take(&mut rt.pending) {
            if p.due > now {
                waiting.push(p);
            } else if now - p.due > LATE_TICKS {
                rt.stats.dropped_late += 1;
                debug!("XIVSIM_AUDIO t={:.3} drop (late by {:.2} s) {} -> {}", now / 60.0, (now - p.due) / 60.0, p.what, p.scd);
            } else if !speed_one {
                rt.stats.muted_speed += 1;
            } else {
                due.push(p);
            }
        }
        rt.pending = waiting;
    }
    for p in due {
        let got = match rt.bank.as_mut().expect("bank").cache.get(&p.scd, p.sound) {
            Slot::Loading => Err(None),
            Slot::Failed(e) => Err(Some(e.to_string())),
            Slot::Ready(c) => Ok(c.clone()),
        };
        let slot = match got {
            Ok(c) => c,
            Err(None) => {
                rt.pending.push(p);
                continue;
            }
            Err(Some(e)) => {
                rt.stats.failed += 1;
                debug!("XIVSIM_AUDIO t={:.3} not played: {} -> {} sound {}: {e}", now / 60.0, p.what, p.scd, p.sound);
                continue;
            }
        };
        let pos = match p.src {
            Src::At(a) => Some(a),
            Src::Entity(e) => entity_pos(v, &e),
        };
        let spatial = slot.channels == 1 && pos.is_some();
        let pos = pos.unwrap_or([head.x, head.y, head.z]);
        if !rt.out_tried && std::env::var("XIVSIM_AUDIO_DEVICE").map(|v| v != "0").unwrap_or(true) {
            rt.out_tried = true;
            rt.out = Out::open();
            if rt.out.is_none() {
                info!("XIVSIM_AUDIO no output device: silent");
            }
        }
        let voice = rt.out.as_ref().and_then(|o| o.play(&slot, volume, spatial.then(|| ears(pos))));
        rt.stats.started += 1;
        debug!(
            "XIVSIM_AUDIO t={:.3} due {:.3} start {} -> {} sound {} entry {} ({} tracks, kind {:?}; first track) {} ch {} Hz {} samples {} ({:.2} s) at ({:.1}, {:.1}, {:.1}) {}",
            now / 60.0,
            p.due / 60.0,
            p.what,
            p.scd,
            p.sound,
            slot.entry,
            slot.tracks,
            slot.kind,
            if spatial { "spatial" } else { "flat" },
            slot.channels,
            slot.rate,
            slot.frames(),
            slot.seconds(),
            pos[0],
            pos[1],
            pos[2],
            if voice.is_some() { "playing" } else { "journal only" }
        );
        if let Some(voice) = voice {
            if rt.paused {
                voice.pause(true);
            }
            rt.voices.push(Live { voice, effect: p.effect, spatial, pos });
            if rt.voices.len() > MAX_VOICES {
                rt.voices.remove(0).voice.stop();
            }
        }
    }

    // --- voices: volume, positions, the finished ones -----------------------------------------------------------------------
    rt.voices.retain(|l| !l.voice.finished());
    for l in &rt.voices {
        l.voice.set_volume(volume);
        if l.spatial {
            l.voice.set_where(ears(l.pos));
        }
    }
}
