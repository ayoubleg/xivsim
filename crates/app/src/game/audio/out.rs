//! The output device and one playing sound. The device is opened when the first sound plays (never at start, never
//! without an audio pack); on the web that is after the click of the lobby, which lets the browser start its audio context
//! (`docs/tech/audio.md` §5, to be checked in a real browser). Linux builds have no output (no alsa): `open` gives `None`
//! and the journal still lists what would play.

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

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::*;
    use rodio::buffer::SamplesBuffer;
    use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, SpatialPlayer};

    pub struct Out {
        sink: MixerDeviceSink,
    }

    pub enum Voice {
        Flat(Player),
        Spatial(SpatialPlayer),
    }

    fn scaled(p: [f32; 3]) -> [f32; 3] {
        let k = 1.0 / REFERENCE_YALMS;
        [p[0] * k, p[1] * k, p[2] * k]
    }

    impl Out {
        pub fn open() -> Option<Out> {
            match DeviceSinkBuilder::open_default_sink() {
                Ok(mut sink) => {
                    sink.log_on_drop(false);
                    Some(Out { sink })
                }
                Err(_) => None,
            }
        }

        /// Starts a clip; `at` = Some for a spatial voice (mono clips only: the caller decides).
        pub fn play(&self, clip: &Clip, volume: f32, at: Option<Where>) -> Option<Voice> {
            let channels = std::num::NonZero::new(clip.channels)?;
            let rate = std::num::NonZero::new(clip.rate)?;
            let data: Vec<rodio::Sample> = clip.pcm.iter().map(|&s| rodio::Sample::from(s) / 32768.0).collect();
            let buf = SamplesBuffer::new(channels, rate, data);
            match at {
                Some(w) => {
                    let p = SpatialPlayer::connect_new(self.sink.mixer(), scaled(w.emitter), scaled(w.left), scaled(w.right));
                    p.set_volume(volume);
                    p.append(buf);
                    Some(Voice::Spatial(p))
                }
                None => {
                    let p = Player::connect_new(self.sink.mixer());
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

#[cfg(target_os = "linux")]
mod imp {
    use super::*;

    pub struct Out;
    pub struct Voice;

    impl Out {
        pub fn open() -> Option<Out> {
            None
        }
        pub fn play(&self, _clip: &Clip, _volume: f32, _at: Option<Where>) -> Option<Voice> {
            None
        }
    }

    impl Voice {
        pub fn set_volume(&self, _v: f32) {}
        pub fn set_where(&self, _w: Where) {}
        pub fn pause(&self, _on: bool) {}
        pub fn finished(&self) -> bool {
            true
        }
        pub fn stop(&self) {}
    }
}

pub use imp::{Out, Voice};
