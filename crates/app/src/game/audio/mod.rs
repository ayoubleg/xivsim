//! Sound effects of the fight (docs/tech/audio.md): from a dedicated audio pack or the public index and the installed
//! game. Without either the output stays closed. Purely client side: the sim never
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
//! - at most [`MAX_VOICES`] play together, the oldest stops first;
//! - the effect voices play into a bus with a soft limiter on the sum, and identical sounds started within a short window do
//!   not add up in full (`bus.rs`, all its constants in that one file); the sound's own volume (`f32 +8` of the `.scd`) is not
//!   applied: its meaning is unproven.
//!
//! The music (`music.rs`, docs/tech/audio.md §5 ter) rides on the same runtime: one track per phase from the index `[music]`, a
//! crossfade between tracks, its own volume and switch; sounds' stops above do not touch it.
//!
//! The scenery ambience (`ambience.rs`, docs/tech/audio.md §7.3): the `AutoPlay` point objects of the layout, flat, at the volume
//! of the client's distance law, looped when the file loops. An independent ambience slider scales their gain.
//!
//! `XIVSIM_AUDIO` (debug level, `RUST_LOG=...xivsim_app::game::audio=debug`) lists every sound started or dropped.
//! `XIVSIM_AUDIO_DEVICE=0` keeps the output closed (the journal still runs: checks without sound).

mod ambience;
mod bank;
mod bus;
mod music;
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

/// A journal line about the cost of the audio system: `info` on the web (no `RUST_LOG` there), `debug` natively.
macro_rules! cost_line {
    ($($t:tt)*) => {{
        #[cfg(target_arch = "wasm32")]
        info!($($t)*);
        #[cfg(not(target_arch = "wasm32"))]
        debug!($($t)*);
    }};
}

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
    Timeline { tmb: String, label: &'static str, aid: u32, at: f64, who: Option<EntityRef>, after: Option<String> },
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

    /// An action timeline plays at `at` (phase ticks) for `who`. `after`: the action's end timeline when this one is its hit timeline,
    /// which starts at the end timeline's `C011` frame (`TmbFrames`).
    pub fn timeline(&mut self, tmb: &str, label: &'static str, aid: u32, at: f64, who: Option<EntityRef>) {
        self.timeline_after(tmb, label, aid, at, who, None);
    }

    /// [`Tap::timeline`] for a hit timeline: `after` = the action's end timeline.
    pub fn timeline_after(&mut self, tmb: &str, label: &'static str, aid: u32, at: f64, who: Option<EntityRef>, after: Option<&str>) {
        let p = tmb.to_ascii_lowercase().replace('\\', "/");
        if self.tmb.contains(&p) {
            let after = after.map(|a| a.to_ascii_lowercase().replace('\\', "/"));
            self.reqs.push(Req::Timeline { tmb: p, label, aid, at, who, after });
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
    /// it was due while its clip was still being decoded (it starts as soon as the clip is ready: late, said in the journal)
    waited: bool,
}

struct Live {
    voice: Voice,
    effect: Option<u64>,
    spatial: bool,
    pos: [f32; 3],
    /// share of the effects volume (`bus::VoiceMerge`: 1 for a sound alone)
    gain: f32,
}

#[derive(Default)]
struct Stats {
    started: u32,
    /// not started: too many identical sounds in the window (`bus::VoiceMerge`)
    merged: u32,
    dropped_late: u32,
    failed: u32,
    muted_speed: u32,
    /// started late because the clip was still decoding at its time
    waited: u32,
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
    /// the device is being opened on its thread
    opening: Option<out::Opening>,
    out_tried: bool,
    pending: Vec<Pending>,
    voices: Vec<Live>,
    last: Option<(f64, u32, u8)>,
    paused: bool,
    stats: Stats,
    merge: bus::VoiceMerge,
    music: music::MusicRt,
    amb: ambience::AmbRt,
    /// web: the audio archive being opened by a task of the page (it answers when it is mounted, or has nothing to say)
    #[cfg(target_arch = "wasm32")]
    web: Option<web::Inbox>,
}

/// The web finds, opens and mounts the audio archive in the background: the fight starts without it, the sound arrives when it is ready.
#[cfg(target_arch = "wasm32")]
mod web {
    use std::cell::RefCell;
    use std::rc::Rc;

    use xivsim_pack::audio::AudioPack;

    /// `None` while it works; `Some(Ok(None))` = no audio archive for this fight; `Some(Err)` = it could not be read.
    pub type Inbox = Rc<RefCell<Option<Result<Option<AudioPack>, String>>>>;

    /// A mounted audio archive supplies its own SCDs. The public index has only
    /// paths and is paired with the local worker, with no request to a server.
    pub(super) async fn sound_file(path: &str) -> Result<Vec<u8>, String> {
        if let Some(local) = path.strip_prefix(xivsim_pack::audio::WEB_GAME_ROOT).and_then(|p| p.strip_prefix('/')) {
            return crate::game::webio::local_file(local).await?.ok_or_else(|| format!("{local}: missing from installation"));
        }
        if let Some(bytes) = crate::game::webio::preferred_file(path).await {
            return Ok(bytes);
        }
        xivsim_pack::xpk_remote::read_virtual(path).await
            .ok_or_else(|| format!("{path}: not a path inside an archive"))??
            .ok_or_else(|| format!("{path}: not in the archive"))
    }

    pub fn start(loc: &str, id: &str) -> Inbox {
        let inbox: Inbox = Default::default();
        let (out, loc, id) = (inbox.clone(), loc.to_string(), id.to_string());
        wasm_bindgen_futures::spawn_local(async move {
            // Public packs carry the list of sounds. Mount it before asking for
            // the site's separate audio archive when the tab has local SCDs.
            if crate::game::webio::local_audio() {
                if let Some(a) = xivsim_pack::xpk_remote::registered(&loc) {
                    if let Ok(Some(index)) = xivsim_pack::audio::from_public_remote(&a, &id).await {
                        *out.borrow_mut() = Some(Ok(Some(index)));
                        return;
                    }
                }
            }
            let r = async {
                let Some(url) = crate::game::load::web_audio_url(&loc, &id).await else { return Ok(None) };
                let a = match xivsim_pack::xpk_remote::registered(&url) {
                    Some(a) => a,
                    None => {
                        let a = xivsim_pack::xpk_remote::RemoteArchive::open(Rc::new(crate::game::load::WebRange), &url).await?;
                        xivsim_pack::xpk_remote::register(a.clone());
                        a
                    }
                };
                let p = xivsim_pack::audio::load_remote(&a).await?;
                if p.for_pack != id {
                    return Err(format!("{url}: audio pack for {:?}, not {id:?}", p.for_pack));
                }
                Ok(Some(p))
            }
            .await;
            let result = if !matches!(&r, Ok(Some(_))) && crate::game::webio::game_ready() {
                match xivsim_pack::xpk_remote::registered(&loc) {
                    Some(a) => match xivsim_pack::audio::from_public_remote(&a, &id).await {
                        Ok(None) => r,
                        local => local,
                    },
                    None => r,
                }
            } else {
                r
            };
            *out.borrow_mut() = Some(result);
        });
        inbox
    }
}

impl AudioRt {
    fn stop_all(&mut self) {
        for v in self.voices.drain(..) {
            v.voice.stop();
        }
        self.pending.clear();
        self.merge.clear();
    }
}

/// The fight is over: sounds stop, the bank and the output go.
pub fn reset(world: &mut World) {
    if let Some(mut rt) = world.get_non_send_mut::<AudioRt>() {
        if let Some(b) = &rt.bank {
            debug!(
                "XIVSIM_AUDIO summary: {} sounds started, {} dropped late, {} not played (missing / undecodable), {} held back by the speed, {} merged (identical sounds in one window); {} KiB of decoded clips kept",
                rt.stats.started,
                rt.stats.dropped_late,
                rt.stats.failed,
                rt.stats.muted_speed,
                rt.stats.merged,
                b.cache.bytes() / 1024
            );
        }
        rt.stop_all();
        rt.music.stop_all();
        rt.amb.stop_all();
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
    app.scene_update(|| drive.after(super::fx::sync).after(super::backdrop::camera).run_if(|bd: Res<super::backdrop::Backdrop>| bd.audible()));
}

fn entity_pos(v: &WorldView, e: &EntityRef) -> Option<[f32; 3]> {
    let p = match e {
        EntityRef::Player(s) => v.players.iter().find(|p| p.slot == *s).map(|p| (p.pos, p.y)),
        EntityRef::Npc(id) => v.npcs.iter().find(|n| n.id == *id).map(|n| (n.pos, n.y)),
    }?;
    let w = super::shapes::to_world(p.0, p.1);
    Some([w.x, w.y + EMIT_HEIGHT, w.z])
}

/// Looks for the audio pack of the fight (once). Native: mounting the combat pack already looked for it (`Pack::audio`: a folder
/// `<id>-audio`, or the archive `<id>-audio.xpk` beside the combat pack or the program; `None` when there is none, without a message;
/// an invalid one was reported there and left out), so it is armed at once. Web: no thread, the archive is opened over HTTP by a
/// task of the page, in the background (`web::start`, polled each frame by `drive_inner`): the fight does not wait for it.
fn load(rt: &mut AudioRt, fx: &mut FxState, st: &Static, opts: &Opts) {
    rt.tried = true;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(pack) = st.pack.audio.as_ref() else { return };
        arm(rt, fx, st, opts, pack);
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = fx;
        rt.web = Some(web::start(&opts.0.pack, st.pack.id()));
    }
}

/// An audio pack is there: the bank, the effect layer's tap, the music and the ambience.
fn arm(rt: &mut AudioRt, fx: &mut FxState, st: &Static, opts: &Opts, pack: &xivsim_pack::audio::AudioPack) {
    let roots = xivsim_pack::xpk::layer_roots(&opts.0.pack, st.pack.base_id.as_deref());
    let bank = Bank::new(pack, pack.root.clone(), roots);
    info!("XIVSIM_AUDIO pack {} read from {}: {} timelines, {} effects with sound, {} of {} files enabled", pack.id, pack.root, bank.tmb.len(), bank.avfx.len(), pack.present.len(), pack.index.file.len());
    fx.snd.avfx = bank.avfx.keys().cloned().collect();
    fx.snd.tmb = bank.tmb.keys().cloned().collect();
    fx.snd.on = true;
    ARMED.store(true, Ordering::Relaxed);
    let phases: Vec<music::PhaseTimes> = st
        .defs
        .phases
        .iter()
        .map(|p| music::PhaseTimes { id: p.id.clone(), pull_offset: p.pull_offset, calls: p.entries.iter().map(|e| (e.call.clone(), e.t)).collect() })
        .collect();
    rt.music.arm(pack, &pack.root, &phases);
    rt.amb.arm(pack);
    rt.bank = Some(bank);
}

#[allow(clippy::too_many_arguments)]
fn drive(
    mut rt: NonSendMut<AudioRt>,
    mut fx: ResMut<FxState>,
    shown: Res<Shown>,
    backdrop: Res<super::backdrop::Backdrop>,
    settings: Option<Res<UiSettings>>,
    rig: Res<Rig>,
    cams: Query<&Transform, With<GameCamera>>,
    st: Option<Res<Static>>,
    opts: Option<Res<Opts>>,
    time: Res<Time<Real>>,
) {
    let rt = &mut *rt;
    let dt = time.delta_secs();
    // without a bank the system returns at once (and takes no time stamp)
    let t0 = rt.bank.is_some().then(bevy::platform::time::Instant::now);
    drive_inner(rt, &mut fx, &shown, settings.as_deref(), &rig, &cams, st.as_deref(), opts.as_deref(), dt, &backdrop);
    // cost of this system, for the journal (every 600 frames while a bank is loaded)
    if let (true, Some(t0)) = (rt.bank.is_some(), t0) {
        let us = t0.elapsed().as_micros() as u64;
        rt.stats.us_total += us;
        rt.stats.us_max = rt.stats.us_max.max(us);
        rt.stats.frames += 1;
        // on the web there is no `RUST_LOG`: the cost lines are at `info` there (the console shows them), `debug` natively
        if us > 2000 {
            cost_line!("XIVSIM_AUDIO slow frame: the audio system took {us} us (voices {}, waiting {})", rt.voices.len(), rt.pending.len());
        }
        if rt.stats.frames % 600 == 0 {
            cost_line!("XIVSIM_AUDIO cost: {} frames, mean {:.1} us, max {} us per frame (voices {}, waiting {})", rt.stats.frames, rt.stats.us_total as f64 / rt.stats.frames as f64, rt.stats.us_max, rt.voices.len(), rt.pending.len());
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
    dt: f32,
    backdrop: &super::backdrop::Backdrop,
) {
    if !rt.tried {
        let (Some(st), Some(opts)) = (st, opts) else { return };
        load(rt, fx, st, opts);
    }
    // web: the audio archive, when the task of the page is done with it (`web::start`)
    #[cfg(target_arch = "wasm32")]
    if rt.bank.is_none() {
        if let Some(r) = rt.web.as_ref().and_then(|i| i.borrow_mut().take()) {
            rt.web = None;
            match (r, st, opts) {
                (Ok(Some(pack)), Some(st), Some(opts)) => arm(rt, fx, st, opts, &pack),
                (Err(e), ..) => info!("XIVSIM_AUDIO no audio pack: {e}"),
                _ => {}
            }
        }
    }
    let Some(bank) = rt.bank.as_mut() else { return };
    bank.cache.pump();
    // the output device opens on its own thread (the frame never waits for it)
    if let Some(o) = rt.opening.as_mut() {
        if let Some(r) = o.poll() {
            rt.opening = None;
            rt.out = r;
            if rt.out.is_none() {
                info!("XIVSIM_AUDIO no output device: silent");
            }
        }
    }
    let Some(v) = shown.view.as_ref() else { return };
    let tick = shown.tick;
    let now = v.phase_tick as f64 + tick.fract();
    // Holding the preview pose stops only its host. The audio keeps playing
    // until the normal scene reset, including the tail of the summoning sound.
    let paused = !backdrop.active() && shown.time.as_ref().is_some_and(|t| t.paused);

    // --- music: follows the fight's clock; a seek puts it where it would stand had the fight been played from the start ----------
    if rt.music.ready {
        // The lobby keeps its scene's track. Its stream and fades still advance
        // in real time, using the loop points in the SCD, independently of VFX.
        let held = backdrop.held_music_time();
        let music_time = held.unwrap_or(now / 60.0);
        // the same test as the stop of the effects below, made before `rt.last` is renewed
        let jumped = held.is_none() && rt.last.is_some_and(|(last, epoch, phase)| {
            let dt = tick - last;
            let dt = if (-BACK_DRIFT_TICKS..0.0).contains(&dt) { 0.0 } else { dt };
            epoch != shown.seek_epoch || dt < 0.0 || dt > SEEK_TICKS || phase != v.phase
        });
        let phase = st.and_then(|s| s.defs.phases.get(v.phase as usize)).map(|p| p.id.as_str()).unwrap_or("");
        let enabled = settings.map(|s| s.music_on && s.music_volume > 0).unwrap_or(true);
        let null_device = std::env::var("XIVSIM_AUDIO_DEVICE").map(|v| v == "0").unwrap_or(false);
        if enabled && !shown.ended() && !null_device && !rt.out_tried && rt.music.has_target(v.phase as usize, music_time) {
            rt.out_tried = true;
            rt.opening = Some(Out::open());
        }
        let c = music::Ctx {
            opening: rt.opening.is_some(),
            phase,
            phase_idx: v.phase as usize,
            t: music_time,
            g: v.pull_offset + music_time,
            jumped,
            ended: shown.ended(),
            paused,
            enabled,
            volume: settings.map(|s| f32::from(s.music_volume) / 100.0).unwrap_or(0.5),
            dt,
            null_device,
        };
        rt.music.step(&c, rt.out.as_ref());
    }

    // --- seeks, phase changes, the end of the run: nothing goes on ------------------------------------------------------
    let seeked = rt.last.is_some_and(|(_, epoch, _)| epoch != shown.seek_epoch);
    let mut stop = shown.ended() || seeked;
    if let Some((last, _, phase)) = rt.last {
        let mut dt = tick - last;
        if (-BACK_DRIFT_TICKS..0.0).contains(&dt) {
            dt = 0.0;
        }
        stop |= dt < 0.0 || dt > SEEK_TICKS || phase != v.phase;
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
        let bank = rt.bank.as_mut().expect("bank");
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
                            waited: false,
                        });
                    }
                }
                Req::Timeline { tmb, label, aid, at, who, after } => {
                    let Some(list) = bank.tmb.get(&tmb).cloned() else { continue };
                    // a hit timeline starts at its action's end timeline's `C011` frame (as the effects of `fx::action_hits`); the
                    // entries of an end or a start timeline keep their own frames
                    let shift = after.as_deref().and_then(|a| bank.tmb_frames(a).map(|f| f.hit_start())).unwrap_or(0);
                    for c in &list {
                        if !bank.has_file(&c.scd) {
                            continue;
                        }
                        add.push(Pending {
                            due: at + f64::from((c.delay + shift).max(0)) * TICKS_PER_FRAME,
                            scd: c.scd.clone(),
                            // a C063 has no sound number: sound 0 (engine choice)
                            sound: 0,
                            what: format!("tmb {tmb} ({label} of action {aid}) C063 delay {}{} (sound 0 assumed)", c.delay, if shift != 0 { format!(" + {shift} (hit timeline starts at the end timeline's C011)") } else { String::new() }),
                            src: who.map(Src::Entity).unwrap_or(Src::At([0.0; 3])),
                            effect: None,
                            waited: false,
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
    let speed_one = shown.time.as_ref().is_none_or(|t| t.speed_num == t.speed_den);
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

    // --- scenery ambience: follows the phase and the listener (ambience.rs) ---------------------------------------------------
    let volume = settings.map(|s| f32::from(s.sound_volume) / 100.0).unwrap_or(0.7);
    {
        let ambience_volume = settings.map(|s| f32::from(s.ambience.min(100)) / 100.0).unwrap_or(0.7);
        let ambience_enabled = settings.is_none_or(|s| s.sound_on);
        let phase = st.and_then(|s| s.defs.phases.get(v.phase as usize)).map(|p| p.id.as_str()).unwrap_or("");
        let null_device = std::env::var("XIVSIM_AUDIO_DEVICE").map(|v| v == "0").unwrap_or(false);
        if ambience_enabled && !shown.ended() && !null_device && !rt.out_tried && rt.amb.has_target(phase) {
            rt.out_tried = true;
            rt.opening = Some(Out::open());
        }
        let c = ambience::Ctx { phase, t: now / 60.0, ended: shown.ended(), paused, seeked, enabled: ambience_enabled, volume: ambience_volume, head };
        let AudioRt { amb, bank, out, .. } = &mut *rt;
        if let Some(bank) = bank.as_mut() {
            amb.step(&c, &mut bank.cache, out.as_ref());
        }
    }

    // --- due sounds ----------------------------------------------------------------------------------------------------------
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
                let mut p = p;
                p.waited = true;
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
            rt.opening = Some(Out::open());
        }
        // the device is still opening (its own thread): the sound waits for it, within its half second
        if rt.opening.is_some() {
            rt.pending.push(p);
            continue;
        }
        // identical sounds started together do not add up in full (engine rule, `bus.rs`)
        let Some(gain) = rt.merge.admit(&p.scd, p.sound, now / 60.0) else {
            rt.stats.merged += 1;
            debug!("XIVSIM_AUDIO t={:.3} merged (too many identical sounds in the window): {} -> {} sound {}", now / 60.0, p.what, p.scd, p.sound);
            continue;
        };
        let voice = rt.out.as_ref().and_then(|o| o.play(&slot, volume * gain, spatial.then(|| ears(pos))));
        rt.stats.started += 1;
        debug!(
            "XIVSIM_AUDIO t={:.3} due {:.3} start {} -> {} sound {} entry {} ({} tracks, kind {:?}; first track) {} ch {} Hz {} samples {} ({:.2} s) at ({:.1}, {:.1}, {:.1}) gain {:.2} {}",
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
            gain,
            if voice.is_some() { "playing" } else { "journal only" }
        );
        if p.waited {
            rt.stats.waited += 1;
            debug!("XIVSIM_AUDIO t={:.3} (the clip above was still decoding at its time {:.3}: started {:.0} ms late)", now / 60.0, p.due / 60.0, (now - p.due) / 0.06);
        }
        if let Some(voice) = voice {
            if rt.paused {
                voice.pause(true);
            }
            rt.voices.push(Live { voice, effect: p.effect, spatial, pos, gain });
            if rt.voices.len() > MAX_VOICES {
                rt.voices.remove(0).voice.stop();
            }
        }
    }

    // --- voices: volume, positions, the finished ones -----------------------------------------------------------------------
    rt.voices.retain(|l| !l.voice.finished());
    for l in &rt.voices {
        l.voice.set_volume(volume * l.gain);
        if l.spatial {
            l.voice.set_where(ears(l.pos));
        }
    }
}
