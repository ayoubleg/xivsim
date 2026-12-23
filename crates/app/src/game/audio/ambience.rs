//! Scenery ambience (docs/tech/audio.md §7.3, docs/tech/audio-re/separam.md): the `Sound` objects of the layout that start on
//! their own (`AutoPlay = 1`) and have the shape of a point, played flat at the volume the client's law gives for the distance
//! to the listener (the same listener as the effects: the followed player, else the seat, else the camera).
//!
//! What is proven (separam.md): the block of parameters (`pack::audio::SoundParam`: r0, r1, RV, volume) and the law
//! `SoundParam::gain` (linear by pieces, 3D distance). What is the engine's, not proven (each also written where it applies):
//! - objects play in the phases the index lists (`phases`), or throughout the fight if the list is empty.
//!   Layers listed in `phase_bound_layers` require an explicit phase assignment;
//! - beyond `r1` the gain is 0 (the client's function writes nothing there);
//! - a `.scd` of the scenery names no sound number in the block: sound 0 of the file, first track; a sound of an unknown kind
//!   (the thunder, kind 4, four tracks) has no readable track and stays silent;
//! - loop: the ADPCM entry's own loop in samples (`Clip::loop_frames`, intro then loop); an entry without loop plays once;
//! - the ambience volume multiplies the gain; the shared `sound_on` switch controls playback;
//! - no occlusion, no pan of the game, no slope limiter, no proximity fade (separam.md §3, §5).
//!
//! Not played: `AutoPlay = 0` objects (trigger unknown), the shapes that are not a point (the space of their vertices is
//! to be checked, separam.md §5), objects whose `.scd` is not in the audio pack. Without an audio pack or without such objects
//! this module does nothing (no thread, no device, no message).

use bevy::prelude::*;
use std::sync::Arc;
use xivsim_pack::audio::{AudioPack, SoundParam, SoundShape};
use xivsim_sim_core::Vec2 as GVec2;

use super::bank::{Cache, Clip, Slot};
use super::out::{Out, Voice};

/// The sound played from the `.scd` of an object (engine choice: the block gives none).
const SOUND_NO: usize = 0;

struct Obj {
    id: u32,
    layer: String,
    scd: String,
    /// Bevy world, yalms
    pos: Vec3,
    param: SoundParam,
    phases: Vec<String>,
    /// the file would not decode: said once, not asked again
    failed: bool,
    /// a one-shot stays done until its layer goes away or playback is reset
    done: bool,
}

struct Live {
    obj: usize,
    voice: Option<Voice>,
    gain: f32,
}

/// What `audio::drive_inner` hands over each frame.
pub struct Ctx<'a> {
    pub phase: &'a str,
    /// phase time, seconds (journal)
    pub t: f64,
    pub ended: bool,
    pub paused: bool,
    /// the playhead moved to a new seek epoch this frame
    pub seeked: bool,
    /// the shared effects switch is on
    pub enabled: bool,
    /// the ambience volume, 0..1
    pub volume: f32,
    pub head: Vec3,
}

#[derive(Default)]
pub struct AmbRt {
    objs: Vec<Obj>,
    live: Vec<Live>,
    paused: bool,
}

fn shown_in(o: &Obj, phase: &str) -> bool {
    o.phases.is_empty() || o.phases.iter().any(|p| p == phase)
}

fn layer_allowed(phase_bound_layers: &[String], layer: &str, phases: &[String]) -> bool {
    !phases.is_empty() || !phase_bound_layers.iter().any(|bound| bound == layer)
}

impl AmbRt {
    /// Lists what plays and what does not (the journal says it). Nothing when the pack has no ambience.
    pub fn arm(&mut self, pack: &AudioPack) {
        let Some(a) = pack.index.ambience.as_ref() else { return };
        let (mut stopped, mut other, mut nofile, mut bad, mut unmapped) = (0, 0, 0, 0, 0);
        for o in &a.object {
            if !layer_allowed(&a.phase_bound_layers, &o.layer, &o.phases) {
                unmapped += 1;
                continue;
            }
            let p = match o.param() {
                Ok(p) => p,
                Err(e) => {
                    bad += 1;
                    debug!("XIVSIM_AUDIO ambience object {} ({}): not played, {e}", o.instance_id, o.layer);
                    continue;
                }
            };
            if !p.auto_play {
                stopped += 1;
                continue;
            }
            if p.shape != SoundShape::Point {
                other += 1;
                debug!("XIVSIM_AUDIO ambience object {} ({}) {}: not played, shape {:?} (the space of its vertices is not proven)", o.instance_id, o.layer, o.scd, p.shape);
                continue;
            }
            if o.scd.is_empty() || !pack.has_file(&o.scd) {
                nofile += 1;
                continue;
            }
            let pos = crate::game::shapes::to_world(GVec2::new(f64::from(o.position[0]), f64::from(o.position[2])), f64::from(o.position[1]));
            self.objs.push(Obj { id: o.instance_id, layer: o.layer.clone(), scd: o.scd.clone(), pos, param: p, phases: o.phases.clone(), failed: false, done: false });
        }
        if a.object.is_empty() {
            return;
        }
        info!(
            "XIVSIM_AUDIO ambience: {} point objects with AutoPlay play ({} of {} objects: {} wait for a trigger we do not know, {} are not points, {} without file, {} unreadable, {} missing a required phase assignment)",
            self.objs.len(),
            a.object.len() - self.objs.len(),
            a.object.len(),
            stopped,
            other,
            nofile,
            bad,
            unmapped
        );
    }

    /// Something would start in this phase (the output is opened for it).
    pub fn has_target(&self, phase: &str) -> bool {
        self.objs.iter().enumerate().any(|(i, o)| shown_in(o, phase) && !o.done && !o.failed && !self.live.iter().any(|l| l.obj == i))
    }

    fn stop_one(&mut self, at: usize, c: &Ctx, why: &str) {
        let l = self.live.remove(at);
        let o = &self.objs[l.obj];
        debug!("XIVSIM_AUDIO t={:.3} ambience stop in phase {}: object {} ({}) {} ({why}), last gain {:.4}", c.t, c.phase, o.id, o.layer, o.scd, l.gain);
        if let Some(v) = l.voice {
            v.stop();
        }
    }

    /// Everything stops (end of the fight).
    pub fn stop_all(&mut self) {
        for l in self.live.drain(..) {
            if let Some(v) = l.voice {
                v.stop();
            }
        }
        for o in &mut self.objs {
            o.done = false;
        }
    }

    pub fn step(&mut self, c: &Ctx, cache: &mut Cache, out: Option<&Out>) {
        if self.objs.is_empty() {
            return;
        }
        if c.seeked {
            self.stop_all();
        }
        if c.paused != self.paused {
            self.paused = c.paused;
            for l in &self.live {
                if let Some(v) = &l.voice {
                    v.pause(c.paused);
                }
            }
        }
        // stops: the layer is gone (phase change), the sound is off, the run is over
        let mut i = 0;
        while i < self.live.len() {
            let o = &self.objs[self.live[i].obj];
            let why = if c.ended {
                Some("end of the run")
            } else if !c.enabled {
                Some("sound off")
            } else if !shown_in(o, c.phase) {
                Some("its layer is not shown in this phase")
            } else {
                None
            };
            match why {
                Some(w) => self.stop_one(i, c, w),
                None => i += 1,
            }
        }
        if c.ended || !c.enabled {
            for o in &mut self.objs {
                o.done = false;
            }
            return;
        }
        for o in &mut self.objs {
            if !shown_in(o, c.phase) {
                o.done = false;
            }
        }
        // gains of the live ones, the ones that ended, the new ones
        let mut i = 0;
        while i < self.live.len() {
            let l = &mut self.live[i];
            let o = &self.objs[l.obj];
            if l.voice.as_ref().is_some_and(|v| v.finished()) {
                self.objs[l.obj].done = true;
                self.stop_one(i, c, "single play ended: no loop in the file");
                continue;
            }
            l.gain = o.param.gain(c.head.distance(o.pos));
            if let Some(v) = &l.voice {
                v.set_volume(c.volume * l.gain);
            }
            i += 1;
        }
        for k in 0..self.objs.len() {
            let o = &self.objs[k];
            if !shown_in(o, c.phase) || o.done || o.failed || self.live.iter().any(|l| l.obj == k) {
                continue;
            }
            let clip: Arc<Clip> = match cache.get(&o.scd, SOUND_NO) {
                Slot::Loading => continue,
                Slot::Failed(e) => {
                    debug!("XIVSIM_AUDIO t={:.3} ambience not played: object {} ({}) {} sound {SOUND_NO}: {e}", c.t, o.id, o.layer, o.scd);
                    self.objs[k].failed = true;
                    continue;
                }
                Slot::Ready(clip) => clip.clone(),
            };
            let d = c.head.distance(o.pos);
            let gain = o.param.gain(d);
            let voice = out.and_then(|out| out.play_flat(&clip, c.volume * gain));
            if let (Some(v), true) = (&voice, c.paused) {
                v.pause(true);
            }
            let p = &o.param;
            debug!(
                "XIVSIM_AUDIO t={:.3} ambience start in phase {}: object {} ({}) {} sound {SOUND_NO} (assumed) {} ch {} Hz {} frames, loop {}, r0 {} r1 {} RV {} volume {}, at ({:.1}, {:.1}, {:.1}), listener {:.1} away, gain {:.4} x setting {:.2} = {:.4} {}",
                c.t,
                c.phase,
                o.id,
                o.layer,
                o.scd,
                clip.channels,
                clip.rate,
                clip.frames(),
                clip.loop_frames.map(|(a, b)| format!("frames {a}..{b}")).unwrap_or_else(|| "none (single play)".into()),
                p.r0,
                p.r1,
                p.range_volume,
                p.volume,
                o.pos.x,
                o.pos.y,
                o.pos.z,
                d,
                gain,
                c.volume,
                c.volume * gain,
                if voice.is_some() { "playing" } else { "journal only" }
            );
            self.live.push(Live { obj: k, voice, gain });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::bank::tests::scd_adpcm;
    use super::*;

    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn param(r0: f32, r1: f32, volume: f32) -> SoundParam {
        SoundParam { shape: SoundShape::Point, auto_play: true, no_far_clip: false, r0, r1, range_volume: 1.0, volume }
    }

    fn ctx(phase: &str, head: Vec3, enabled: bool, ended: bool) -> Ctx<'_> {
        Ctx { phase, t: 0.0, ended, paused: false, seeked: false, enabled, volume: 0.5, head }
    }

    /// An object shown in `p2` only, a real (synthetic) file, no device: it starts with its phase, follows the distance law, goes
    /// with the phase, and the switch and the end of the run stop it. One that is shown in every phase stays through the change.
    #[test]
    fn objects_follow_their_phase_the_distance_and_the_switches() {
        let dir = std::env::temp_dir().join(format!("xivsim-amb-test-{}", std::process::id()));
        let _cleanup = Cleanup(dir.clone());
        std::fs::create_dir_all(dir.join("game")).unwrap();
        std::fs::write(dir.join("game/a.scd"), scd_adpcm(2, 0x01, &[&[0, 0, 0, 0]])).unwrap();
        let mut cache = Cache::new(dir.to_string_lossy().into_owned());
        let obj = |id, phases: &[&str]| Obj {
            id,
            layer: "l".into(),
            scd: "a.scd".into(),
            pos: Vec3::new(10.0, 0.0, 0.0),
            param: param(10.0, 30.0, 0.8),
            phases: phases.iter().map(|s| s.to_string()).collect(),
            failed: false,
            done: false,
        };
        let mut amb = AmbRt { objs: vec![obj(1, &["p2"]), obj(2, &[])], ..Default::default() };
        let step = |amb: &mut AmbRt, cache: &mut Cache, c: &Ctx| {
            // the file is decoded off the main thread: ask until it is ready
            for _ in 0..200 {
                cache.pump();
                amb.step(c, cache, None);
                if !amb.live.is_empty() || !amb.has_target(c.phase) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        let live = |amb: &AmbRt| amb.live.iter().map(|l| amb.objs[l.obj].id).collect::<Vec<_>>();
        let head = Vec3::new(20.0, 0.0, 0.0);
        step(&mut amb, &mut cache, &ctx("p1", head, true, false));
        assert_eq!(live(&amb), vec![2], "only the object of every phase in p1");
        step(&mut amb, &mut cache, &ctx("p2", head, true, false));
        assert_eq!(live(&amb), vec![2, 1]);
        // 10 yalms away = r0: full gain times the volume 0.8
        assert!((amb.live[0].gain - 0.8).abs() < 1e-6, "{}", amb.live[0].gain);
        // 25 away: (25 - 10) / 20 of the way down
        amb.step(&ctx("p2", Vec3::new(35.0, 0.0, 0.0), true, false), &mut cache, None);
        assert!((amb.live[0].gain - 0.8 * (1.0 - 15.0 / 20.0)).abs() < 1e-6);
        // beyond r1: silence (engine choice), still live
        amb.step(&ctx("p2", Vec3::new(100.0, 0.0, 0.0), true, false), &mut cache, None);
        assert_eq!(amb.live[0].gain, 0.0);
        // the phase that has no such layer takes it away
        amb.step(&ctx("p3", head, true, false), &mut cache, None);
        assert_eq!(live(&amb), vec![2]);
        amb.step(&ctx("p3", head, false, false), &mut cache, None);
        assert!(amb.live.is_empty(), "switch off");
        step(&mut amb, &mut cache, &ctx("p2", head, true, false));
        assert_eq!(live(&amb), vec![1, 2]);
        amb.step(&ctx("p2", head, true, true), &mut cache, None);
        assert!(amb.live.is_empty(), "end of the run");

        // A device-free mixer supplies a finished one-shot and an active loop.
        use rodio::{Player, Source};
        let channels = std::num::NonZeroU16::new(1).unwrap();
        let rate = std::num::NonZeroU32::new(48_000).unwrap();
        let (mixer, mut samples) = rodio::mixer::mixer(channels, rate);
        let c = ctx("p2", head, true, false);
        step(&mut amb, &mut cache, &c);
        assert_eq!(live(&amb), vec![1, 2]);
        amb.live[0].voice = Some(Voice::Flat(Player::connect_new(&mixer)));
        let looping = Player::connect_new(&mixer);
        looping.append(rodio::buffer::SamplesBuffer::new(channels, rate, vec![0.25, 0.5]).repeat_infinite());
        amb.live[1].voice = Some(Voice::Flat(looping));
        amb.step(&c, &mut cache, None);
        assert_eq!(live(&amb), vec![2], "a finished one-shot stays finished in its layer");

        for (volume, expected) in [(0.0, 0.0), (0.75, 0.6)] {
            amb.step(&Ctx { volume, ..c }, &mut cache, None);
            assert_eq!(live(&amb), vec![2]);
            samples.by_ref().take(16).for_each(drop);
            let Some(Voice::Flat(voice)) = &amb.live[0].voice else {
                panic!("changing volume replaced the loop");
            };
            assert!(!voice.empty(), "the loop outlives its original sample buffer");
            assert!((voice.volume() - expected).abs() < 1e-6);
        }

        amb.step(&ctx("p3", head, true, false), &mut cache, None);
        assert_eq!(live(&amb), vec![2]);
        amb.step(&c, &mut cache, None);
        assert_eq!(live(&amb), vec![2, 1], "the one-shot rearms when its layer returns");
        amb.live[1].voice = Some(Voice::Flat(Player::connect_new(&mixer)));
        amb.step(&c, &mut cache, None);
        assert_eq!(live(&amb), vec![2]);
        amb.step(&Ctx { seeked: true, ..c }, &mut cache, None);
        assert_eq!(live(&amb), vec![1, 2], "seeking rearms the current layer");
        amb.live[0].voice = Some(Voice::Flat(Player::connect_new(&mixer)));
        amb.step(&c, &mut cache, None);
        assert_eq!(live(&amb), vec![2], "a later frame does not reapply the seek");
    }

    #[test]
    fn skips_only_unassigned_objects_in_phase_bound_layers() {
        let phase_bound = ["sound.lgb:Spot".into()];
        assert!(!layer_allowed(&phase_bound, "sound.lgb:Spot", &[]));
        assert!(layer_allowed(&phase_bound, "sound.lgb:Spot", &["p2".into()]));
        assert!(layer_allowed(&phase_bound, "sound.lgb:Other", &[]));
        assert!(layer_allowed(&[], "sound.lgb:Spot", &[]));
    }
}
