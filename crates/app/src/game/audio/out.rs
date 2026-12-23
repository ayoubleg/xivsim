//! The output device and one playing sound. The device is opened when the first sound plays (never at start, never
//! without an audio pack); on the web that is after the click of the lobby, which lets the browser start its audio context
//! (and `web/index.html` resumes any context that was created before the first click or key). When no device can be opened
//! (none exists, or the audio library is unusable) `open` gives `None`, the engine goes on silent and the journal still lists
//! what would play. Linux goes through ALSA (rodio / cpal), which PipeWire and PulseAudio serve through their ALSA layer.

use super::bank::Clip;

/// Spatialisation of a sound: engine choices, not the game's curves (`docs/tech/audio.md` §5).
///
/// rodio's spatial source gives each ear `min(1 / d^2, 1)` of the sound (d = distance emitter to ear in its own units) and
/// a small left / right balance; that is the law used. Its unit is stretched so that full volume holds up to
/// [`REFERENCE_YALMS`] and the volume then falls as `1 / d^2`; the ears sit [`EAR_YALMS`] either side of the listener.
pub const REFERENCE_YALMS: f32 = 10.0;
pub const EAR_YALMS: f32 = 1.0;

/// Positions given to the backend: emitter, left ear, right ear (Bevy world, yalms).
#[derive(Clone, Copy, Debug)]
pub struct Where {
    pub emitter: [f32; 3],
    pub left: [f32; 3],
    pub right: [f32; 3],
}

mod imp {
    use super::*;
    use rodio::mixer::{Mixer, MixerSource};
    use rodio::source::Zero;
    use rodio::{DeviceSinkBuilder, Player, Source, SpatialPlayer};

    pub struct Out {
        /// The device's mixer (the device itself lives on its own thread, see `open`; on the web, which has no thread, it lives here).
        device: Mixer,
        #[cfg(not(target_arch = "wasm32"))]
        _held: std::sync::mpsc::Sender<()>,
        #[cfg(target_arch = "wasm32")]
        _sink: rodio::MixerDeviceSink,
        /// The effects bus: every effect voice plays into it; the music and the looped ambience go straight to the device.
        /// A soft limiter (`bus.rs`) sits between this bus and the device.
        bus: Mixer,
    }

    /// The effects bus' output: the mixer of the effect voices through the limiter, one frame at a time.
    struct LimitedBus {
        inner: MixerSource,
        lim: super::super::bus::Limiter,
        frame: Vec<rodio::Sample>,
        next: usize,
    }

    impl LimitedBus {
        fn new(inner: MixerSource) -> LimitedBus {
            let channels = inner.channels().get() as usize;
            let lim = super::super::bus::Limiter::new(channels, inner.sample_rate().get());
            LimitedBus { inner, lim, frame: vec![0.0; channels], next: channels }
        }
    }

    impl Iterator for LimitedBus {
        type Item = rodio::Sample;
        fn next(&mut self) -> Option<rodio::Sample> {
            if self.next >= self.frame.len() {
                for s in self.frame.iter_mut() {
                    *s = self.inner.next()?;
                }
                self.lim.process(&mut self.frame);
                self.next = 0;
            }
            let s = self.frame[self.next];
            self.next += 1;
            Some(s)
        }
    }

    impl Source for LimitedBus {
        fn current_span_len(&self) -> Option<usize> {
            None
        }
        fn channels(&self) -> rodio::ChannelCount {
            self.inner.channels()
        }
        fn sample_rate(&self) -> rodio::SampleRate {
            self.inner.sample_rate()
        }
        fn total_duration(&self) -> Option<std::time::Duration> {
            None
        }
    }

    pub enum Voice {
        Flat(Player),
        Spatial(SpatialPlayer),
    }

    /// The music: a stream (`music::MusicSource`) on its own player.
    pub struct MusicVoice(Player);

    impl MusicVoice {
        pub fn set_volume(&self, v: f32) {
            self.0.set_volume(v);
        }
        pub fn pause(&self, on: bool) {
            if on {
                self.0.pause();
            } else {
                self.0.play();
            }
        }
    }

    impl Drop for MusicVoice {
        fn drop(&mut self) {
            self.0.stop();
        }
    }

    /// A clip played over and over from `loop_frames.0` once it reaches `loop_frames.1` (the intro first), at the clip's own rate.
    struct LoopSource {
        clip: std::sync::Arc<Clip>,
        pos: usize,
        start: usize,
        end: usize,
    }

    impl Iterator for LoopSource {
        type Item = rodio::Sample;
        fn next(&mut self) -> Option<rodio::Sample> {
            if self.pos >= self.end {
                self.pos = self.start;
            }
            let s = self.clip.pcm.get(self.pos).copied()?;
            self.pos += 1;
            Some(rodio::Sample::from(s) / 32768.0)
        }
    }

    impl rodio::Source for LoopSource {
        fn current_span_len(&self) -> Option<usize> {
            None
        }
        fn channels(&self) -> rodio::ChannelCount {
            std::num::NonZero::new(self.clip.channels).unwrap_or(std::num::NonZero::new(1).expect("1"))
        }
        fn sample_rate(&self) -> rodio::SampleRate {
            std::num::NonZero::new(self.clip.rate).unwrap_or(std::num::NonZero::new(44_100).expect("rate"))
        }
        fn total_duration(&self) -> Option<std::time::Duration> {
            None
        }
    }

    /// A clip played once. The samples are converted to `f32` one by one on the audio thread (the clip is shared, not copied): a clip
    /// of several seconds used to be copied and converted whole on the main thread at the frame it started.
    struct ClipSource {
        clip: std::sync::Arc<Clip>,
        pos: usize,
    }

    impl Iterator for ClipSource {
        type Item = rodio::Sample;
        fn next(&mut self) -> Option<rodio::Sample> {
            let s = self.clip.pcm.get(self.pos).copied()?;
            self.pos += 1;
            Some(rodio::Sample::from(s) / 32768.0)
        }
        fn size_hint(&self) -> (usize, Option<usize>) {
            let n = self.clip.pcm.len().saturating_sub(self.pos);
            (n, Some(n))
        }
    }

    impl rodio::Source for ClipSource {
        fn current_span_len(&self) -> Option<usize> {
            Some(self.clip.pcm.len().saturating_sub(self.pos))
        }
        fn channels(&self) -> rodio::ChannelCount {
            std::num::NonZero::new(self.clip.channels).unwrap_or(std::num::NonZero::new(1).expect("1"))
        }
        fn sample_rate(&self) -> rodio::SampleRate {
            std::num::NonZero::new(self.clip.rate).unwrap_or(std::num::NonZero::new(44_100).expect("rate"))
        }
        fn total_duration(&self) -> Option<std::time::Duration> {
            Some(std::time::Duration::from_secs_f64(self.clip.seconds()))
        }
    }

    fn scaled(p: [f32; 3]) -> [f32; 3] {
        let k = 1.0 / REFERENCE_YALMS;
        [p[0] * k, p[1] * k, p[2] * k]
    }

    /// Output buffers to try, in milliseconds, best first; 0 = the library's own default (50 ms in rodio 0.22).
    ///
    /// A sound handed to the output is heard after at least one buffer, and up to two (the one the device is playing, then the
    /// one being filled): rodio's default of 50 ms put a sound 50 to 100 ms behind its image on every machine (measured by
    /// configuration, `docs/tech/audio.md` "Synchronisation du son"). 10 ms first, then 20, then the default when the device
    /// refuses. `XIVSIM_AUDIO_BUFFER_MS=<n>` forces one value (then the default as the last resort); `0` = the default only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn buffer_ladder(env: Option<&str>) -> Vec<u32> {
        match env.and_then(|v| v.trim().parse::<u32>().ok()) {
            Some(0) => vec![0],
            Some(ms) => vec![ms.min(500), 0],
            None => vec![10, 20, 0],
        }
    }

    /// Frames of a buffer of `ms` milliseconds at `rate` Hz (even, at least 64).
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn buffer_frames(rate: u32, ms: u32) -> u32 {
        (((u64::from(rate) * u64::from(ms) / 1000) as u32).max(64) + 1) & !1
    }

    /// The default output, opened with the smallest buffer it accepts (see [`buffer_ladder`]).
    #[cfg(not(target_arch = "wasm32"))]
    fn open_low_latency() -> Result<rodio::MixerDeviceSink, rodio::DeviceSinkError> {
        use rodio::cpal::traits::{DeviceTrait, HostTrait};
        let env = std::env::var("XIVSIM_AUDIO_BUFFER_MS").ok();
        let rate = rodio::cpal::default_host().default_output_device().and_then(|d| d.default_output_config().ok()).map(|c| c.sample_rate());
        for ms in buffer_ladder(env.as_deref()) {
            let frames = rate.filter(|_| ms > 0).map(|r| buffer_frames(r, ms));
            let opened = match frames {
                Some(f) => DeviceSinkBuilder::from_default_device().and_then(|b| b.with_buffer_size(rodio::cpal::BufferSize::Fixed(f)).open_stream()),
                None if ms == 0 => DeviceSinkBuilder::open_default_sink(),
                None => continue,
            };
            match opened {
                Ok(sink) => {
                    let shown = sink.config().sample_rate().get();
                    let (frames, ms) = match sink.config().buffer_size() {
                        rodio::cpal::BufferSize::Fixed(n) => (*n, f64::from(*n) * 1000.0 / f64::from(shown)),
                        rodio::cpal::BufferSize::Default => (0, 0.0),
                    };
                    bevy::log::info!("XIVSIM_AUDIO output: {shown} Hz, {} channels, buffer {frames} frames = {ms:.1} ms", sink.config().channel_count().get());
                    return Ok(sink);
                }
                Err(e) => bevy::log::info!("XIVSIM_AUDIO output: a {ms} ms buffer was refused ({e}); trying the next"),
            }
        }
        DeviceSinkBuilder::open_default_sink()
    }

    /// The device being opened on its thread.
    #[cfg(not(target_arch = "wasm32"))]
    pub struct Opening {
        rx: Option<std::sync::mpsc::Receiver<Option<(Mixer, Mixer)>>>,
        held: Option<std::sync::mpsc::Sender<()>>,
    }

    /// The device, opened at once (the web has no thread: the browser's audio context is created here and starts after the user's
    /// first click or key, `web/index.html`).
    #[cfg(target_arch = "wasm32")]
    pub struct Opening {
        done: Option<Option<Out>>,
    }

    #[cfg(target_arch = "wasm32")]
    impl Opening {
        pub fn poll(&mut self) -> Option<Option<Out>> {
            self.done.take()
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    impl Opening {
        /// `None` while it opens; `Some(None)` when there is no device (or the thread could not start); `Some(Some(out))` when ready.
        pub fn poll(&mut self) -> Option<Option<Out>> {
            let Some(rx) = &self.rx else { return Some(None) };
            match rx.try_recv() {
                Ok(Some((device, bus))) => Some(self.held.take().map(|_held| Out { device, bus, _held })),
                Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(None),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
            }
        }
    }

    impl Out {
        /// Web: opens the default output (a Web Audio context) on this thread, the only one there is; the answer is ready at once.
        #[cfg(target_arch = "wasm32")]
        pub fn open() -> Opening {
            let done = match DeviceSinkBuilder::open_default_sink() {
                Ok(mut sink) => {
                    sink.log_on_drop(false);
                    let (channels, rate) = (sink.config().channel_count(), sink.config().sample_rate());
                    let (bus, src) = rodio::mixer::mixer(channels, rate);
                    bus.add(Zero::new(channels, rate));
                    sink.mixer().add(LimitedBus::new(src));
                    Some(Out { device: sink.mixer().clone(), bus, _sink: sink })
                }
                Err(e) => {
                    bevy::log::info!("XIVSIM_AUDIO web: no output device: {e}");
                    None
                }
            };
            Opening { done: Some(done) }
        }

        /// Opens the default device on a thread of its own, which keeps the device (and its audio API state) for as long as the `Out`
        /// lives: the main thread (the frame) never touches the device itself, only the mixers it feeds.
        /// Returns at once: the opening (15 ms and more, measured) goes on in that thread and [`Opening::poll`] gives the result.
        #[cfg(not(target_arch = "wasm32"))]
        pub fn open() -> Opening {
            let (tx, rx) = std::sync::mpsc::channel::<Option<(Mixer, Mixer)>>();
            let (stop, held) = std::sync::mpsc::channel::<()>();
            let spawned = std::thread::Builder::new()
                .name("xivsim-audio-device".into())
                .spawn(move || match open_low_latency() {
                    Ok(mut sink) => {
                        sink.log_on_drop(false);
                        let (channels, rate) = (sink.config().channel_count(), sink.config().sample_rate());
                        let (bus, src) = rodio::mixer::mixer(channels, rate);
                        // a mixer with no source ends: the silence keeps the bus on the device between effects
                        bus.add(Zero::new(channels, rate));
                        sink.mixer().add(LimitedBus::new(src));
                        let _ = tx.send(Some((sink.mixer().clone(), bus)));
                        // held until the `Out` is dropped (the sender disconnects)
                        while held.recv().is_ok() {}
                        drop(sink);
                    }
                    Err(_) => {
                        let _ = tx.send(None);
                    }
                })
                .is_ok();
            Opening { rx: spawned.then_some(rx), held: Some(stop) }
        }

        /// Starts the music stream at `volume`.
        pub fn play_music(&self, src: crate::game::audio::music::MusicSource, volume: f32) -> Option<MusicVoice> {
            let p = Player::connect_new(&self.device);
            p.set_volume(volume);
            p.append(src);
            Some(MusicVoice(p))
        }

        /// Starts a clip on a flat player (no spatialisation: the caller sets the volume each frame from its own law); it loops
        /// over `clip.loop_frames` when it has them, else plays once.
        pub fn play_flat(&self, clip: &std::sync::Arc<Clip>, volume: f32) -> Option<Voice> {
            let channels = std::num::NonZero::new(clip.channels)?;
            std::num::NonZero::new(clip.rate)?;
            let p = Player::connect_new(&self.device);
            p.set_volume(volume);
            match clip.loop_frames {
                Some((s, e)) => {
                    let c = channels.get() as usize;
                    p.append(LoopSource { clip: clip.clone(), pos: 0, start: s * c, end: e * c });
                }
                None => return self.play_on(&self.device, clip, volume, None),
            }
            Some(Voice::Flat(p))
        }

        /// Starts an effect clip on the effects bus (limited); `at` = Some for a spatial voice (mono clips only: the caller decides).
        pub fn play(&self, clip: &std::sync::Arc<Clip>, volume: f32, at: Option<Where>) -> Option<Voice> {
            self.play_on(&self.bus, clip, volume, at)
        }

        fn play_on(&self, mixer: &Mixer, clip: &std::sync::Arc<Clip>, volume: f32, at: Option<Where>) -> Option<Voice> {
            std::num::NonZero::new(clip.channels)?;
            std::num::NonZero::new(clip.rate)?;
            let buf = ClipSource { clip: clip.clone(), pos: 0 };
            match at {
                Some(w) => {
                    let p = SpatialPlayer::connect_new(mixer, scaled(w.emitter), scaled(w.left), scaled(w.right));
                    p.set_volume(volume);
                    p.append(buf);
                    Some(Voice::Spatial(p))
                }
                None => {
                    let p = Player::connect_new(mixer);
                    p.set_volume(volume);
                    p.append(buf);
                    Some(Voice::Flat(p))
                }
            }
        }
    }

    impl Voice {
        pub fn set_volume(&self, v: f32) {
            match self {
                Voice::Flat(p) => p.set_volume(v),
                Voice::Spatial(p) => p.set_volume(v),
            }
        }
        pub fn set_where(&self, w: Where) {
            if let Voice::Spatial(p) = self {
                p.set_emitter_position(scaled(w.emitter));
                p.set_left_ear_position(scaled(w.left));
                p.set_right_ear_position(scaled(w.right));
            }
        }
        pub fn pause(&self, on: bool) {
            match (self, on) {
                (Voice::Flat(p), true) => p.pause(),
                (Voice::Flat(p), false) => p.play(),
                (Voice::Spatial(p), true) => p.pause(),
                (Voice::Spatial(p), false) => p.play(),
            }
        }
        pub fn finished(&self) -> bool {
            match self {
                Voice::Flat(p) => p.empty(),
                Voice::Spatial(p) => p.empty(),
            }
        }
        pub fn stop(&self) {
            match self {
                Voice::Flat(p) => p.stop(),
                Voice::Spatial(p) => p.stop(),
            }
        }
    }
}

pub use imp::{MusicVoice, Opening, Out, Voice};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::imp::{buffer_frames, buffer_ladder};

    /// The output buffer is what puts a sound behind its image: 50 ms (rodio's default at any rate) against 10 ms asked for here.
    #[test]
    fn the_output_buffer_asked_for_is_small_and_even() {
        for rate in [44_100u32, 48_000, 96_000] {
            let f = buffer_frames(rate, 10);
            assert_eq!(f % 2, 0);
            let ms = f64::from(f) * 1000.0 / f64::from(rate);
            assert!((9.9..=10.5).contains(&ms), "{rate} Hz: {f} frames = {ms} ms");
            // rodio 0.22's default is `nearest_multiple_of_two(rate / 20)`: 50 ms
            assert!(buffer_frames(rate, 50) > 4 * f);
        }
        assert_eq!(buffer_frames(48_000, 0), 64, "never a zero-frame buffer");
    }

    #[test]
    fn the_ladder_ends_on_the_library_default() {
        assert_eq!(buffer_ladder(None), vec![10, 20, 0]);
        assert_eq!(buffer_ladder(Some("35")), vec![35, 0]);
        assert_eq!(buffer_ladder(Some("0")), vec![0]);
        assert_eq!(buffer_ladder(Some("abc")), vec![10, 20, 0]);
        assert_eq!(buffer_ladder(Some("100000")), vec![500, 0]);
    }
}
