//! The effects bus: a soft limiter on the sum of the effect voices, and the rule that stops identical sounds started together
//! from adding up in full (docs/tech/audio.md §5 bis, "Bus des effets").
//!
//! Everything here is a **choice of the engine**, not the game's mix: the game's own mixing is not known and is not
//! reproduced. Every constant lives in this file (and nowhere else); the numbers were picked to keep a crowded fight from
//! being much louder than a quiet one, and checked by the tests below (peak and RMS of the bus output for 1, 4, 8, 16 sounds),
//! not by ear.
//!
//! - [`Limiter`]: look-ahead peak limiter on the stereo-linked sum. Under [`THRESHOLD`] the gain is exactly 1 (a lone sound is
//!   not modified); above it the level follows a smooth tanh knee that tends to [`CURVE_CEILING`]; the gain falls over
//!   [`LOOKAHEAD_S`] (the signal is delayed by as much, so the fall is done before the loud part arrives: no overshoot, no hard clip)
//!   and comes back with the slow time constant [`RELEASE_S`] (no pumping). A last soft guard keeps any residue under
//!   [`FINAL_CEILING`].
//! - [`VoiceMerge`]: instances of the same sound (same file and sound number) started inside [`SAME_SOUND_WINDOW_S`] of each
//!   other (eight players hit by the same impact on the same frame) do not add up: the n-th plays at [`SAME_SOUND_DECAY`]^(n - 1)
//!   of its volume, and from the [`SAME_SOUND_MAX`]-th on is not started at all.

/// Level (peak of the stereo frame, after the user's volume) up to which the limiter does nothing. 0.7 is the default effects
/// volume times a full-scale clip: a lone sound at the default volume is not touched.
pub const THRESHOLD: f32 = 0.7;
/// Level the knee tends to for a very large input (the limiter's ceiling, as a curve).
pub const CURVE_CEILING: f32 = 0.92;
/// Absolute ceiling of the output: a soft guard on the residue the look-ahead leaves (a few percent at most).
pub const FINAL_CEILING: f32 = 0.98;
/// Look-ahead, and so the attack: the gain has fallen to the level the loud part needs when that part leaves the delay line.
pub const LOOKAHEAD_S: f32 = 0.0015;
/// Release time constant: slow on purpose, so the level does not pump.
pub const RELEASE_S: f32 = 0.25;
/// Instances of one sound started within this window (seconds of play time) count as one group.
pub const SAME_SOUND_WINDOW_S: f64 = 0.1;
/// Gain factor of each further instance in a group: the n-th plays at `DECAY^(n - 1)`.
pub const SAME_SOUND_DECAY: f32 = 0.6;
/// Past this many instances in one window the extra ones are not started.
pub const SAME_SOUND_MAX: usize = 4;

/// Output level for a peak input level `p` (>= 0): identity up to the threshold, then `T + (C - T) tanh((p - T) / (C - T))`.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub fn knee(p: f32, t: f32, c: f32) -> f32 {
    if p <= t {
        p
    } else {
        t + (c - t) * ((p - t) / (c - t)).tanh()
    }
}

/// Look-ahead soft limiter on interleaved frames (stereo-linked: one gain for all channels of a frame).
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub struct Limiter {
    channels: usize,
    look: usize,
    /// the delay line: `look` frames
    delay: Vec<f32>,
    /// the gain each frame in the delay line asks for
    need: Vec<f32>,
    pos: usize,
    gain: f32,
    att: f32,
    rel: f32,
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
impl Limiter {
    pub fn new(channels: usize, rate: u32) -> Limiter {
        let channels = channels.max(1);
        let look = ((LOOKAHEAD_S * rate as f32) as usize).max(2);
        // attack: a quarter of the look-ahead as time constant, so 98 % of the fall is done when the frame leaves
        let att = 1.0 - (-4.0 / look as f32).exp();
        let rel = 1.0 - (-1.0 / (RELEASE_S * rate as f32)).exp();
        Limiter { channels, look, delay: vec![0.0; look * channels], need: vec![1.0; look], pos: 0, gain: 1.0, att, rel }
    }

    /// Delay of the output behind the input, in frames.
    #[cfg(test)]
    pub fn latency(&self) -> usize {
        self.look
    }

    /// Current gain (1 = untouched).
    #[cfg(test)]
    pub fn gain(&self) -> f32 {
        self.gain
    }

    /// Takes one input frame (`self.channels` samples) and writes the output frame, `latency()` frames late.
    pub fn process(&mut self, frame: &mut [f32]) {
        let c = self.channels;
        let peak = frame.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let need = if peak > THRESHOLD { knee(peak, THRESHOLD, CURVE_CEILING) / peak } else { 1.0 };
        let slot = self.pos * c;
        // the frame leaving the line, and the new one taking its place
        let mut out = [0.0f32; 8];
        let out = &mut out[..c.min(8)];
        out.copy_from_slice(&self.delay[slot..slot + out.len()]);
        self.delay[slot..slot + out.len()].copy_from_slice(&frame[..out.len()]);
        self.need[self.pos] = need;
        self.pos = (self.pos + 1) % self.look;
        // the gain the loudest frame of the line (this one included) asks for
        let target = self.need.iter().fold(1.0f32, |m, g| m.min(*g));
        let k = if target < self.gain { self.att } else { self.rel };
        self.gain += (target - self.gain) * k;
        for (o, s) in frame.iter_mut().zip(out.iter()) {
            *o = guard(*s * self.gain);
        }
    }
}

/// The last soft guard: nothing above [`FINAL_CEILING`], smooth from [`CURVE_CEILING`] (where the limiter's own curve stops).
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn guard(y: f32) -> f32 {
    let a = y.abs();
    if a <= CURVE_CEILING {
        y
    } else {
        knee(a, CURVE_CEILING, FINAL_CEILING).copysign(y)
    }
}

/// Which instances of the same sound have just started (see the module doc).
#[derive(Default)]
pub struct VoiceMerge {
    /// (file, sound number, play time in seconds) of the recent starts
    recent: Vec<(String, usize, f64)>,
}

impl VoiceMerge {
    /// A sound `(scd, sound)` is about to start at play time `t` (seconds). `Some(gain)` = start it at that fraction of its volume,
    /// `None` = not started (too many identical ones in the window).
    pub fn admit(&mut self, scd: &str, sound: usize, t: f64) -> Option<f32> {
        self.recent.retain(|(_, _, s)| t - *s < SAME_SOUND_WINDOW_S && t >= *s - 1.0);
        let n = self.recent.iter().filter(|(f, k, _)| f == scd && *k == sound).count();
        if n >= SAME_SOUND_MAX {
            return None;
        }
        self.recent.push((scd.to_string(), sound, t));
        Some(SAME_SOUND_DECAY.powi(n as i32))
    }

    pub fn clear(&mut self) {
        self.recent.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// Deterministic noise in [-1, 1].
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        }
    }

    /// A 0.6 s effect-like sound: a tone and noise under a fast attack and a decay, scaled to a full-scale peak.
    fn sound(seed: u64) -> Vec<f32> {
        let mut r = Lcg(seed);
        let f = 180.0 + 130.0 * (seed % 7) as f32;
        let n = (RATE as f32 * 0.6) as usize;
        let mut v: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let env = (1.0 - (-t * 400.0).exp()) * (-t * 5.0).exp();
                env * (0.6 * (std::f32::consts::TAU * f * t).sin() + 0.4 * r.next())
            })
            .collect();
        let m = v.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        v.iter_mut().for_each(|s| *s /= m);
        v
    }

    /// Mixes mono sounds on a stereo bus at the user's volume `vol`; returns (the plain sum, the bus output, the latency).
    /// `merge`: the same-sound rule applies (every sound starts on the same frame; `same` = they are all the same file).
    fn mix(sounds: &[Vec<f32>], same: bool, merge: bool, vol: f32) -> (Vec<f32>, Vec<f32>, usize) {
        let mut vm = VoiceMerge::default();
        let mut gains = Vec::new();
        for i in 0..sounds.len() {
            let file = if same { "same.scd".to_string() } else { format!("s{i}.scd") };
            gains.push(if merge { vm.admit(&file, 0, 0.0) } else { Some(1.0) });
        }
        let n = sounds.iter().map(|s| s.len()).max().unwrap_or(0);
        let mut plain = Vec::with_capacity(n);
        for i in 0..n {
            let mut s = 0.0;
            for (snd, g) in sounds.iter().zip(&gains) {
                if let (Some(x), Some(g)) = (snd.get(i), g) {
                    s += x * g * vol;
                }
            }
            plain.push(s);
        }
        let mut lim = Limiter::new(2, RATE);
        let lat = lim.latency();
        let mut out = Vec::with_capacity(n + lat);
        for i in 0..n + lat {
            let x = plain.get(i).copied().unwrap_or(0.0);
            let mut f = [x, x];
            lim.process(&mut f);
            out.push(f[0]);
        }
        (plain, out, lat)
    }

    fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    }

    /// RMS over the first 0.6 s of play (the sounds' length).
    fn rms(v: &[f32]) -> f32 {
        let n = ((RATE as f32 * 0.6) as usize).min(v.len());
        (v[..n].iter().map(|s| s * s).sum::<f32>() / n as f32).sqrt()
    }

    /// Ceilings of the bus output checked below (peak, RMS over the sounds' length), at the default volume 0.7.
    const PEAK_CEILING: f32 = FINAL_CEILING;
    const RMS_CEILING: f32 = 0.30;

    #[test]
    fn a_lone_sound_is_not_modified() {
        let s = sound(1);
        let (plain, out, lat) = mix(&[s], false, true, 0.7);
        assert!(peak(&plain) <= THRESHOLD + 1e-6);
        for i in 0..plain.len() {
            assert_eq!(out[i + lat], plain[i], "sample {i}");
        }
    }

    #[test]
    fn the_bus_keeps_peak_and_rms_under_the_ceilings() {
        println!("   N | kind      | before: peak rms | limiter only: peak rms | limiter + voice rule: peak rms");
        for n in [1usize, 4, 8, 16] {
            for (kind, same) in [("same", true), ("different", false)] {
                let sounds: Vec<Vec<f32>> = (0..n).map(|i| sound(if same { 1 } else { 1 + i as u64 })).collect();
                // before: the engine as it was (plain sum, every voice at full volume, no limiter)
                let (before, _, _) = mix(&sounds, same, false, 0.7);
                // after: the same-sound rule, then the limiter
                let (_, out, _) = mix(&sounds, same, true, 0.7);
                let (_, lim_only, _) = mix(&sounds, same, false, 0.7);
                println!(
                    "{n:>4} | {kind:<9} | {:>11.3} {:.3} | {:>17.3} {:.3} | {:>22.3} {:.3}",
                    peak(&before),
                    rms(&before),
                    peak(&lim_only),
                    rms(&lim_only),
                    peak(&out),
                    rms(&out)
                );
                assert!(peak(&lim_only) <= PEAK_CEILING && rms(&lim_only) <= RMS_CEILING);
                assert!(peak(&out) <= PEAK_CEILING, "{kind} x{n}: peak {}", peak(&out));
                assert!(rms(&out) <= RMS_CEILING, "{kind} x{n}: rms {}", rms(&out));
            }
        }
    }

    #[test]
    fn the_limiter_alone_holds_the_ceiling_without_the_voice_rule() {
        // the worst case: 16 different sounds, no merge rule at all
        let sounds: Vec<Vec<f32>> = (0..16).map(|i| sound(1 + i)).collect();
        let (_, out, _) = mix(&sounds, false, false, 1.0);
        assert!(peak(&out) <= FINAL_CEILING, "peak {}", peak(&out));
        assert!(rms(&out) <= RMS_CEILING, "rms {}", rms(&out));
    }

    #[test]
    fn the_gain_comes_back_after_a_loud_passage() {
        let mut lim = Limiter::new(2, RATE);
        for i in 0..RATE / 10 {
            let x = 4.0 * (i as f32 * 0.1).sin();
            lim.process(&mut [x, x]);
        }
        assert!(lim.gain() < 0.4, "gain {}", lim.gain());
        // silence: the release is slow (time constant RELEASE_S), back above 0.95 within a few of them
        let mut t = 0.0;
        while lim.gain() < 0.95 {
            lim.process(&mut [0.0, 0.0]);
            t += 1.0 / RATE as f32;
            assert!(t < 5.0 * RELEASE_S, "release too slow");
        }
        assert!(t > 0.05, "release too fast ({t} s): it would pump");
    }

    #[test]
    fn identical_sounds_in_the_window_do_not_add_in_full() {
        let mut vm = VoiceMerge::default();
        let gains: Vec<Option<f32>> = (0..8).map(|_| vm.admit("a.scd", 0, 1.0)).collect();
        assert_eq!(gains[0], Some(1.0));
        assert_eq!(gains[1], Some(SAME_SOUND_DECAY));
        assert!(gains[SAME_SOUND_MAX..].iter().all(|g| g.is_none()));
        let sum: f32 = gains.iter().flatten().sum();
        assert!(sum < 1.0 / (1.0 - SAME_SOUND_DECAY) + 1e-3, "sum {sum}");
        // another sound, or the same one later, is not touched
        assert_eq!(vm.admit("b.scd", 0, 1.0), Some(1.0));
        assert_eq!(vm.admit("a.scd", 1, 1.0), Some(1.0));
        assert_eq!(vm.admit("a.scd", 0, 1.0 + SAME_SOUND_WINDOW_S + 0.01), Some(1.0));
    }
}
