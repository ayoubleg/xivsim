//! Music of the fight (docs/tech/audio.md §5 ter): the Ogg Vorbis of the audio pack's `[music]` index, decoded as a stream by
//! `lewton` on a worker thread, looped at the page the `.scd` names, one track per phase, a short crossfade between tracks.
//! The web has no thread: the file is read from the archive by a task of the page, then [`web::Decoder`] decodes it a few packets
//! per frame within a time budget ([`web::BUDGET_MS`]) into the same queue the audio output pulls from.
//!
//! Two parts: [`Track`] / [`Stream`] (the pure decoding, tested on the real files) and [`MusicRt`] (what plays when, driven from
//! `audio::drive_inner`). The sim never knows; nothing here touches it.
//!
//! Rules that are the engine's, not the game's (each is written where it applies and in the doc):
//! - which track: the state at a moment is the last assignment before it, in the order (phase, time in the phase). An assignment is a
//!   phase row of the index (from the start of the phase) or a `[[music.event]]` (a track, or silence, `after` seconds from a `call` of
//!   the phase's timeline). `proof` says where it comes from: "replay" (packets of recorded runs), "table" (a game table),
//!   "secondary" (a note of ours or a public source, NOT proven by the game files, said so in the journal); "none" or a phase the
//!   index does not list assigns nothing: what plays goes on, nothing is invented. Because the state is computed from the moment,
//!   starting in the middle of a fight, rewinding or seeking gives the music of that moment;
//! - a change of track is a linear crossfade of [`FADE_SECS`] (engine choice); the same track in the next phase is not restarted;
//!   silence (the game's null track) is a fade out; a pause pauses the music; the end of the run stops it;
//! - four-channel tracks are folded to stereo ([`downmix_quad`]);
//! - the loop resumes at the Ogg page the `.scd` names, from the sample position the page before it states (exact, see [`Track`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use lewton::audio::{read_audio_packet_generic, PreviousWindowRight};
use lewton::header::{read_header_ident, read_header_setup, IdentHeader, SetupHeader};
use lewton::samples::InterleavedSamples;
use xivsim_pack::audio::AudioPack;

use super::out::{MusicVoice, Out};

/// A journal line about a track starting: `info` on the web (no `RUST_LOG` there), `debug` natively.
macro_rules! track_line {
    ($($t:tt)*) => {{
        #[cfg(target_arch = "wasm32")]
        info!($($t)*);
        #[cfg(not(target_arch = "wasm32"))]
        debug!($($t)*);
    }};
}

/// Crossfade (and fade-in) length, seconds: an engine choice, the game's own fade is not in the files we read.
pub const FADE_SECS: f32 = 2.0;
/// Frames per message of the decode thread, and messages kept ahead (about a second of audio).
const CHUNK_FRAMES: usize = 4096;
const AHEAD: usize = 12;

// ---------------------------------------------------------------------------------------------------------------------------
// The Ogg stream
// ---------------------------------------------------------------------------------------------------------------------------

struct PageRef {
    offset: usize,
    end: usize,
    /// granule position as stored (-1: no packet ends on the page)
    granule: i64,
    /// last packet that ends on this page
    last_packet: Option<usize>,
}

/// Where a loop resumes (see [`Track::open`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopPoint {
    /// the packet decoded first after the wrap, only to prime the overlap (it outputs nothing): the one before the last packet
    /// that ends on the page before the loop page
    pub prime_packet: usize,
    /// decoder position (frames) of the output of the packet after `prime_packet`
    pub prime_pos: u64,
    /// sample (frame) position of the loop start: the granule of the page before the loop page
    pub start_frame: u64,
    /// the loop page starts in the middle of a packet (that packet is decoded whole from the page before)
    pub page_inside_packet: bool,
}

/// A decoded Ogg Vorbis file: its packets cut out of the pages, the headers read, the loop resolved.
pub struct Track {
    arena: Vec<u8>,
    /// (start, end) in `arena`
    packets: Vec<(usize, usize)>,
    #[cfg_attr(not(test), allow(dead_code))] // read by the tests
    pages: Vec<PageRef>,
    /// granule of the page a packet is the last to end on (-1: none)
    packet_granule: Vec<i64>,
    ident: IdentHeader,
    setup: SetupHeader,
    pub channels: u16,
    pub rate: u32,
    first_audio: usize,
    /// the packets before this index play (the end of the loop region, or of the file)
    end_packet: usize,
    /// granule at the end of the played region
    pub end_frame: u64,
    pub loop_point: Option<LoopPoint>,
    /// why a loop was asked for but not set up
    pub loop_note: Option<String>,
}

impl Track {
    /// `ogg` = the decrypted headers followed by the audio stream (`SoundEntry::vorbis_ogg`), `header_len` = the headers' bytes
    /// (so the stream starts there), `loop_bytes` = (start, end) in bytes of the stream as the `.scd` stores them.
    ///
    /// The loop: its start is the offset of an Ogg page, its end the end of a page (the stream size in every file seen). The
    /// sample position where it resumes is the granule `G` of the page that comes before the start page (the last packet `j` that
    /// ends there). lewton hands out a packet's samples up to where the next overlap begins, so its position after packet `j` can
    /// be ahead of `G` (long to short windows); the packet sizes are known without decoding (`get_decoded_sample_count`). To resume
    /// exactly at `G`, packet `j - 1` is decoded first and its output dropped (it only primes the window overlap, the same state a
    /// continuous decode has there), packet `j` follows and its first `G - position` frames are dropped, then decoding goes on:
    /// the samples that follow are those of a continuous decode from `G`, bit for bit (test `the_loop_resumes_exactly`).
    pub fn open(ogg: &[u8], header_len: usize, loop_bytes: Option<(u32, u32)>) -> Result<Track, String> {
        let mut arena = Vec::with_capacity(ogg.len());
        let mut packets: Vec<(usize, usize)> = Vec::new();
        let mut pages: Vec<PageRef> = Vec::new();
        let mut pos = 0usize;
        let mut pkt_start = 0usize;
        // per packet: the page it starts on, and the granule of the page it ends (-1: it is not the last to end there)
        let mut start_page: Vec<usize> = Vec::new();
        let mut pkt_page: Option<usize> = None;
        let mut packet_granule: Vec<i64> = Vec::new();
        while pos < ogg.len() {
            if pos + 27 > ogg.len() || &ogg[pos..pos + 4] != b"OggS" {
                return Err(format!("no Ogg page at byte {pos}"));
            }
            let granule = i64::from_le_bytes(ogg[pos + 6..pos + 14].try_into().expect("8 bytes"));
            let nseg = ogg[pos + 26] as usize;
            let table = ogg.get(pos + 27..pos + 27 + nseg).ok_or("page table cut short")?;
            let mut at = pos + 27 + nseg;
            let mut last = None;
            for &lace in table {
                let seg = ogg.get(at..at + lace as usize).ok_or("page data cut short")?;
                arena.extend_from_slice(seg);
                at += lace as usize;
                let sp = *pkt_page.get_or_insert(pages.len());
                if lace < 255 {
                    packets.push((pkt_start, arena.len()));
                    start_page.push(sp);
                    packet_granule.push(-1);
                    pkt_page = None;
                    pkt_start = arena.len();
                    last = Some(packets.len() - 1);
                }
            }
            if let (Some(l), true) = (last, granule >= 0) {
                packet_granule[l] = granule;
            }
            pages.push(PageRef { offset: pos, end: at, granule, last_packet: last });
            pos = at;
        }
        if packets.len() < 4 {
            return Err("fewer than 4 packets".into());
        }
        let p = |i: usize| &arena[packets[i].0..packets[i].1];
        let ident = read_header_ident(p(0)).map_err(|e| format!("ident header: {e:?}"))?;
        let setup = read_header_setup(p(2), ident.audio_channels, (ident.blocksize_0, ident.blocksize_1)).map_err(|e| format!("setup header: {e:?}"))?;
        let channels = u16::from(ident.audio_channels);
        let rate = ident.audio_sample_rate;
        // the audio starts with the first packet after the header pages
        let first_audio = 3;
        let mut end_packet = packets.len();
        let mut end_frame = pages.last().map(|g| g.granule.max(0) as u64).unwrap_or(0);
        let mut loop_point = None;
        let mut loop_note = None;
        if let Some((ls, le)) = loop_bytes {
            let want_start = header_len + ls as usize;
            let want_end = header_len + le as usize;
            let lp = pages.iter().position(|g| g.offset == want_start);
            let ep = pages.iter().position(|g| g.end == want_end);
            match (lp, ep) {
                (Some(l), Some(e)) if l >= 1 && pages[l - 1].granule >= 0 && pages[l - 1].last_packet.is_some() && pages[e].granule >= 0 && pages[e].last_packet.is_some() => {
                    let j = pages[l - 1].last_packet.expect("checked");
                    let g = pages[l - 1].granule as u64;
                    let page_inside_packet = start_page.get(j + 1).is_some_and(|&p| p != l);
                    // decoder position after each packet, from the sizes alone (the first audio packet outputs nothing)
                    let mut cum = 0u64;
                    let mut before_j = 0u64;
                    for i in first_audio + 1..=j {
                        before_j = cum;
                        cum += lewton::audio::get_decoded_sample_count(&ident, &setup, p(i)).map_err(|e| format!("packet {i}: {e:?}"))? as u64;
                    }
                    if j > first_audio + 1 && before_j <= g && g <= cum {
                        loop_point = Some(LoopPoint { prime_packet: j - 1, prime_pos: before_j, start_frame: g, page_inside_packet });
                        end_packet = pages[e].last_packet.expect("checked") + 1;
                        end_frame = pages[e].granule as u64;
                    } else {
                        loop_note = Some(format!("loop start granule {g} is outside packet {j}'s output {before_j}..{cum}: not resumed exactly, no loop"));
                    }
                }
                _ => loop_note = Some(format!("loop bytes {ls}..{le} do not name page boundaries with a granule (start page {lp:?}, end page {ep:?})")),
            }
        }
        Ok(Track { arena, packets, pages, packet_granule, ident, setup, channels, rate, first_audio, end_packet, end_frame, loop_point, loop_note })
    }

    /// True when `byte` (counted from the start of the Ogg data given to `open`) is the first byte of a page.
    #[cfg(test)]
    pub fn is_page_start(&self, byte: usize) -> bool {
        self.pages.iter().any(|g| g.offset == byte)
    }
}

/// What one decoding step did.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// this many frames were appended
    Frames(usize),
    /// the loop was taken: the next frames are those after the loop start
    Wrapped,
    /// the end of the file (no loop)
    End,
}

/// The decoder walking a [`Track`]; steps one packet at a time.
pub struct Stream {
    track: Arc<Track>,
    pwr: PreviousWindowRight,
    next: usize,
    /// frame position of the next output
    pub pos: u64,
    pub loops: u32,
    /// packets whose output ended away from the granule their page states (0 on every file seen)
    pub drift: u32,
    pub looping: bool,
    /// after a wrap: the frame position the output starts from (the packets before it only prime the decoder)
    skip_until: Option<u64>,
}

impl Stream {
    pub fn new(track: Arc<Track>, looping: bool) -> Stream {
        let next = track.first_audio;
        Stream { looping: looping && track.loop_point.is_some(), track, pwr: PreviousWindowRight::new(), next, pos: 0, loops: 0, drift: 0, skip_until: None }
    }

    /// Decodes the next packet, appending interleaved f32 frames to `out`.
    pub fn step(&mut self, out: &mut Vec<f32>) -> Result<Step, String> {
        let t = &*self.track;
        if self.next >= t.end_packet {
            return match (self.looping, t.loop_point) {
                (true, Some(lp)) => {
                    self.pwr = PreviousWindowRight::new();
                    self.next = lp.prime_packet;
                    self.pos = lp.prime_pos;
                    self.skip_until = Some(lp.start_frame);
                    self.loops += 1;
                    Ok(Step::Wrapped)
                }
                _ => Ok(Step::End),
            };
        }
        let (s, e) = t.packets[self.next];
        let dec: InterleavedSamples<f32> = read_audio_packet_generic(&t.ident, &t.setup, &t.arena[s..e], &mut self.pwr).map_err(|e| format!("packet {}: {e:?}", self.next))?;
        let ch = t.channels as usize;
        let mut frames = dec.samples.len() / ch.max(1);
        let mut samples = dec.samples;
        // the page's granule: where the output stands after the last packet that ends on it
        let at_end = self.next + 1 == t.end_packet;
        if at_end && self.pos + frames as u64 > t.end_frame {
            frames = t.end_frame.saturating_sub(self.pos) as usize;
            samples.truncate(frames * ch);
        } else if t.packet_granule[self.next] >= 0 && self.skip_until.is_none() && self.pos + (frames as u64) < t.packet_granule[self.next] as u64 {
            // lewton is never behind a page's granule (it can be ahead: it hands samples out up to the next overlap)
            self.drift += 1;
        }
        let from = self.pos;
        self.pos += frames as u64;
        self.next += 1;
        // after a wrap: drop what comes before the loop start
        let mut skip = 0usize;
        if let Some(g) = self.skip_until {
            skip = (g.saturating_sub(from) as usize).min(frames);
            if self.pos >= g {
                self.skip_until = None;
            }
        }
        out.extend_from_slice(&samples[skip * ch..]);
        Ok(Step::Frames(frames - skip))
    }

    /// Positions the stream so that the next output is frame `frame` of the file (a first play, no wrap): the same priming as a loop
    /// wrap (see [`Track::open`]), from the packet whose output covers `frame`; the packet sizes are read without decoding. The samples
    /// that follow are those of a continuous decode from `frame` (test `a_seek_resumes_exactly`).
    pub fn seek(&mut self, frame: u64) -> Result<(), String> {
        let t = &*self.track;
        if frame >= t.end_frame {
            return Err(format!("frame {frame} is past the end of the played region ({})", t.end_frame));
        }
        self.pwr = PreviousWindowRight::new();
        self.skip_until = None;
        self.loops = 0;
        if frame == 0 {
            self.next = t.first_audio;
            self.pos = 0;
            return Ok(());
        }
        let p = |i: usize| &t.arena[t.packets[i].0..t.packets[i].1];
        // the decoder's position after each packet from the sizes alone (the first audio packet outputs nothing)
        let mut cum = 0u64;
        for i in t.first_audio + 1..t.end_packet {
            let before = cum;
            cum += lewton::audio::get_decoded_sample_count(&t.ident, &t.setup, p(i)).map_err(|e| format!("packet {i}: {e:?}"))? as u64;
            if frame <= cum {
                self.next = i - 1;
                self.pos = before;
                self.skip_until = Some(frame);
                return Ok(());
            }
        }
        Err(format!("frame {frame} is not covered by any packet"))
    }
}

// ---------------------------------------------------------------------------------------------------------------------------
// Where the music stands: a pure function of the fight's clock
// ---------------------------------------------------------------------------------------------------------------------------

/// A music position that differs by less than this many seconds from the wanted one is kept after a jump of the fight's clock (a
/// small jump, a pause and resume): no cut for nothing. An engine choice.
pub const NEAR_SECS: f64 = 1.0;

/// Where a track is `elapsed` frames after it began, in the file's own frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// the next frame to play (before the end, or inside the loop region after one or more wraps)
    At(u64),
    /// no loop and the file is over: nothing plays
    Over,
}

/// The position of a track `elapsed` frames after it began playing from frame 0: `end` is the end of the played region, `loop_start` the
/// frame a wrap resumes from (both read from the file, `Info`). Played once, the position is `elapsed` until `end`; with a loop it
/// then cycles through `loop_start..end` (what the stream does on its own, one wrap after the other).
pub fn place_at(elapsed: u64, end: u64, loop_start: Option<u64>) -> Place {
    if elapsed < end {
        return Place::At(elapsed);
    }
    match loop_start {
        Some(s) if s < end => Place::At(s + (elapsed - s) % (end - s)),
        _ => Place::Over,
    }
}

/// How far apart two positions are, frames; on a loop two positions in the loop region are also close across the wrap.
pub fn gap_frames(have: Place, want: Place, end: u64, loop_start: Option<u64>) -> u64 {
    match (have, want) {
        (Place::Over, Place::Over) => 0,
        (Place::At(a), Place::At(b)) => {
            let d = a.abs_diff(b);
            match loop_start {
                Some(s) if s < end && a >= s && b >= s => d.min((end - s).saturating_sub(d)),
                _ => d,
            }
        }
        _ => u64::MAX,
    }
}

/// Opens the stream of a track `from_secs` after it began (see [`place_at`]): `None` when the file is over by then (no loop).
fn begin(track: &Arc<Track>, from_secs: f64) -> Result<Option<(Stream, u64)>, String> {
    let elapsed = (from_secs.max(0.0) * track.rate as f64).round() as u64;
    let mut s = Stream::new(track.clone(), true);
    match place_at(elapsed, track.end_frame, track.loop_point.map(|l| l.start_frame)) {
        Place::Over => Ok(None),
        Place::At(f) => {
            s.seek(f)?;
            Ok(Some((s, f)))
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------
// The worker thread and the source rodio pulls from
// ---------------------------------------------------------------------------------------------------------------------------

/// What the decode thread tells the main thread.
#[derive(Default)]
pub struct Shared {
    pub loops: AtomicU32,
    /// the file frame the stream began from (set with `info`: the wanted position, see [`place_at`])
    pub start_frame: AtomicU64,
    /// frames of silence played because the decode thread was behind (the sound card asked, nothing was ready)
    pub underruns: AtomicU32,
    pub done: AtomicBool,
    pub info: Mutex<Option<Info>>,
    pub failed: Mutex<Option<String>>,
}

#[derive(Clone, Debug)]
pub struct Info {
    pub frames: u64,
    pub loop_start_frame: Option<u64>,
    pub loop_end_frame: Option<u64>,
    pub loop_inside_packet: bool,
    pub loop_note: Option<String>,
}

struct Msg {
    samples: Vec<f32>,
    /// this message starts at the loop start
    wrap: bool,
}

/// Interleaved f32 pulled from the decode thread; silence (whole frames) while the thread is behind; ends when it is gone.
pub struct MusicSource {
    rx: Receiver<Msg>,
    cur: Vec<f32>,
    idx: usize,
    channels: u16,
    rate: u32,
    silence: u16,
    shared: Arc<Shared>,
}

impl Iterator for MusicSource {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.idx >= self.cur.len() {
            if self.silence > 0 {
                self.silence -= 1;
                return Some(0.0);
            }
            match self.rx.try_recv() {
                Ok(m) => {
                    if m.wrap {
                        self.shared.loops.fetch_add(1, Ordering::Relaxed);
                    }
                    self.cur = m.samples;
                    self.idx = 0;
                    if self.cur.is_empty() {
                        return self.next();
                    }
                }
                Err(TryRecvError::Empty) => {
                    self.shared.underruns.fetch_add(1, Ordering::Relaxed);
                    self.silence = self.channels.saturating_sub(1);
                    return Some(0.0);
                }
                Err(TryRecvError::Disconnected) => return None,
            }
        }
        let s = self.cur[self.idx];
        self.idx += 1;
        Some(s)
    }
}

impl MusicSource {
    /// Takes `frames` frames as a sound card would (the journal-only output).
    pub fn pull(&mut self, frames: usize) {
        for _ in 0..frames * self.channels as usize {
            if self.next().is_none() {
                break;
            }
        }
    }
}

impl rodio::Source for MusicSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        std::num::NonZero::new(self.channels).unwrap_or(std::num::NonZero::new(2).expect("2"))
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        std::num::NonZero::new(self.rate).unwrap_or(std::num::NonZero::new(44_100).expect("rate"))
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

/// Channels a music stream of `channels` channels is played with. Four-channel tracks (front pair, rear pair: BGM 725 of TEA) are folded to
/// stereo by [`downmix_quad`] (an engine choice): rodio would otherwise drop the rear pair.
pub fn out_channels(channels: u16) -> u16 {
    if channels == 4 {
        2
    } else {
        channels
    }
}

/// Folds interleaved quad frames (Vorbis order: front left, front right, rear left, rear right) to stereo: each side is its front channel
/// plus the rear one at -3 dB, scaled by the sum of the gains so that a full-scale input cannot exceed full scale (engine choice).
///
/// Listening aid: `XIVSIM_MUSIC_QUAD=front` or `rear` plays one pair alone (to hear whether the two pairs are two layers of
/// the track rather than a front and a rear of one mix).
pub fn downmix_quad(quad: &[f32]) -> Vec<f32> {
    const REAR: f32 = std::f32::consts::FRAC_1_SQRT_2;
    const NORM: f32 = 1.0 / (1.0 + REAR);
    static PAIR: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    let pair = *PAIR.get_or_init(|| match std::env::var("XIVSIM_MUSIC_QUAD").as_deref() {
        Ok("front") => Some(0),
        Ok("rear") => Some(2),
        _ => None,
    });
    if let Some(p) = pair {
        return quad.chunks_exact(4).flat_map(|f| [f[p], f[p + 1]]).collect();
    }
    let mut out = Vec::with_capacity(quad.len() / 2);
    for f in quad.chunks_exact(4) {
        out.push((f[0] + REAR * f[2]) * NORM);
        out.push((f[1] + REAR * f[3]) * NORM);
    }
    out
}

/// Reads and decodes a music `.scd` (`path`): its first Vorbis entry. `Err` text for the journal.
pub fn open_scd(bytes: &[u8]) -> Result<Track, String> {
    let scd = xivsim_xivformats::scd::ScdFile::parse(bytes).map_err(|e| e.to_string())?;
    let e = scd.entries.iter().find(|e| e.codec == xivsim_xivformats::scd::Codec::Vorbis).ok_or("no Vorbis entry")?;
    let ogg = e.vorbis_ogg().map_err(|e| e.to_string())?;
    let header_len = ogg.len() - e.data.len();
    Track::open(&ogg, header_len, e.vorbis_loop().map(|l| (l.start_byte, l.end_byte)))
}

/// What the main thread has to run each frame to feed a stream: nothing natively (a thread does it), the [`web::Decoder`] on the web.
#[cfg(not(target_arch = "wasm32"))]
pub type Pump = ();
#[cfg(target_arch = "wasm32")]
pub type Pump = web::Decoder;

/// Starts the decoding of the music file `path` on the page's single thread (web): the read of the file starts, [`Pump`] decodes.
#[cfg(target_arch = "wasm32")]
pub fn spawn(path: String, channels: u16, rate: u32, from_secs: f64) -> (MusicSource, Arc<Shared>, Pump) {
    let (tx, rx) = std::sync::mpsc::sync_channel::<Msg>(AHEAD);
    let shared = Arc::new(Shared::default());
    let dec = web::Decoder::new(path, channels, rate, from_secs, tx, shared.clone());
    (MusicSource { rx, cur: Vec::new(), idx: 0, channels: out_channels(channels), rate, silence: 0, shared: shared.clone() }, shared, dec)
}

/// The decoding of the music without a thread (web): the file is read by a task of the page (`xpk_remote`, `Range` requests), then one
/// frame at a time [`Decoder::pump`] opens the Ogg and decodes packets into the queue the output pulls from, never for longer than
/// [`BUDGET_MS`] (one packet is the smallest step: a few tenths of a millisecond).
#[cfg(target_arch = "wasm32")]
pub mod web {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc::{SyncSender, TrySendError};

    /// Time the decoding of one frame may take, milliseconds.
    pub const BUDGET_MS: f64 = 2.5;

    enum State {
        /// the file is being read
        Reading(Rc<RefCell<Option<Result<Vec<u8>, String>>>>),
        /// read; the Ogg is opened on the next pump (its own frame: the pages are cut out and the headers read)
        Opening(Vec<u8>),
        Decoding { stream: Box<Stream>, buf: Vec<f32>, wrap: bool, held: Option<Msg> },
        Done,
    }

    pub struct Decoder {
        state: State,
        tx: SyncSender<Msg>,
        shared: Arc<Shared>,
        channels: u16,
        rate: u32,
        /// seconds into the track the stream is wanted at when the request was made, and when that was (the read of the file takes
        /// time on a slow link: the stream begins that much later in the track)
        from_secs: f64,
        asked: bevy::platform::time::Instant,
    }

    impl Decoder {
        pub(super) fn new(path: String, channels: u16, rate: u32, from_secs: f64, tx: SyncSender<Msg>, shared: Arc<Shared>) -> Decoder {
            let inbox: Rc<RefCell<Option<Result<Vec<u8>, String>>>> = Default::default();
            let out = inbox.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let r = match xivsim_pack::xpk_remote::read_virtual(&path).await {
                    Some(Ok(Some(b))) => Ok(b),
                    Some(Ok(None)) => Err(format!("{path}: not in the archive")),
                    Some(Err(e)) => Err(e),
                    None => Err(format!("{path}: not a path inside an archive")),
                };
                *out.borrow_mut() = Some(r);
            });
            Decoder { state: State::Reading(inbox), tx, shared, channels, rate, from_secs, asked: bevy::platform::time::Instant::now() }
        }

        fn fail(&mut self, e: String) {
            *self.shared.failed.lock().unwrap() = Some(e);
            self.shared.done.store(true, Ordering::Relaxed);
            self.state = State::Done;
        }

        /// One frame of work.
        pub fn pump(&mut self) {
            match &mut self.state {
                State::Done => {}
                State::Reading(inbox) => {
                    let got = inbox.borrow_mut().take();
                    match got {
                        Some(Ok(bytes)) => self.state = State::Opening(bytes),
                        Some(Err(e)) => self.fail(e),
                        None => {}
                    }
                }
                State::Opening(_) => {
                    let State::Opening(bytes) = std::mem::replace(&mut self.state, State::Done) else { return };
                    match open_scd(&bytes) {
                        Ok(t) if t.channels == self.channels && t.rate == self.rate => {
                            let t = Arc::new(t);
                            let started = match begin(&t, self.from_secs + self.asked.elapsed().as_secs_f64()) {
                                Ok(s) => s,
                                Err(e) => return self.fail(e),
                            };
                            let Some((stream, at)) = started else {
                                // the file is over (no loop) at that point of the fight: nothing to play
                                self.shared.done.store(true, Ordering::Relaxed);
                                self.state = State::Done;
                                return;
                            };
                            self.shared.start_frame.store(at, Ordering::Relaxed);
                            *self.shared.info.lock().unwrap() = Some(Info {
                                frames: t.end_frame,
                                loop_start_frame: t.loop_point.map(|l| l.start_frame),
                                loop_end_frame: t.loop_point.map(|_| t.end_frame),
                                loop_inside_packet: t.loop_point.is_some_and(|l| l.page_inside_packet),
                                loop_note: t.loop_note.clone(),
                            });
                            let buf = Vec::with_capacity(CHUNK_FRAMES * self.channels as usize * 2);
                            self.state = State::Decoding { stream: Box::new(stream), buf, wrap: false, held: None };
                        }
                        Ok(t) => self.fail(format!("the index says {} ch {} Hz, the stream is {} ch {} Hz", self.channels, self.rate, t.channels, t.rate)),
                        Err(e) => self.fail(e),
                    }
                }
                State::Decoding { .. } => self.decode(),
            }
        }

        fn decode(&mut self) {
            let t0 = bevy::platform::time::Instant::now();
            let channels = self.channels.max(1) as usize;
            loop {
                let State::Decoding { stream, buf, wrap, held } = &mut self.state else { return };
                // a message the queue had no room for goes first
                if let Some(m) = held.take() {
                    match self.tx.try_send(m) {
                        Ok(()) => {}
                        Err(TrySendError::Full(m)) => {
                            *held = Some(m);
                            return;
                        }
                        Err(TrySendError::Disconnected(_)) => {
                            self.state = State::Done;
                            return;
                        }
                    }
                }
                let r = match stream.step(buf) {
                    Ok(r) => r,
                    Err(e) => return self.fail(e),
                };
                let frames = buf.len() / channels;
                let flush = matches!(r, Step::Wrapped | Step::End) || frames >= CHUNK_FRAMES;
                if flush && !buf.is_empty() {
                    let samples = if channels == 4 { downmix_quad(&std::mem::take(buf)) } else { std::mem::take(buf) };
                    *held = Some(Msg { samples, wrap: std::mem::take(wrap) });
                }
                match r {
                    Step::Wrapped => *wrap = true,
                    Step::End => {
                        // the last message goes out on the next pumps, then the stream is over
                        if held.is_none() {
                            self.shared.done.store(true, Ordering::Relaxed);
                            self.state = State::Done;
                        }
                        return;
                    }
                    Step::Frames(_) => {}
                }
                if t0.elapsed().as_secs_f64() * 1000.0 > BUDGET_MS {
                    return;
                }
            }
        }
    }
}

/// Starts the decoding of the music file `path` on its own thread. The source plays what it produces.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn(path: String, channels: u16, rate: u32, from_secs: f64) -> (MusicSource, Arc<Shared>, Pump) {
    let (tx, rx) = std::sync::mpsc::sync_channel::<Msg>(AHEAD);
    let shared = Arc::new(Shared::default());
    let sh = shared.clone();
    let spawned = std::thread::Builder::new().name("xivsim-music-decode".into()).spawn(move || {
        let run = || -> Result<(), String> {
            let bytes = xivsim_pack::xpk::read_file(&path).map_err(|e| format!("{path}: {e}"))?;
            let track = Arc::new(open_scd(&bytes)?);
            drop(bytes);
            if track.channels != channels || track.rate != rate {
                return Err(format!("{path}: the index says {channels} ch {rate} Hz, the stream is {} ch {} Hz", track.channels, track.rate));
            }
            let Some((mut s, at)) = begin(&track, from_secs)? else {
                // the file is over (no loop) at that point of the fight: nothing to play
                return Ok(());
            };
            sh.start_frame.store(at, Ordering::Relaxed);
            *sh.info.lock().unwrap() = Some(Info {
                frames: track.end_frame,
                loop_start_frame: track.loop_point.map(|l| l.start_frame),
                loop_end_frame: track.loop_point.map(|_| track.end_frame),
                loop_inside_packet: track.loop_point.is_some_and(|l| l.page_inside_packet),
                loop_note: track.loop_note.clone(),
            });
            let mut buf: Vec<f32> = Vec::with_capacity(CHUNK_FRAMES * channels as usize * 2);
            let mut wrap = false;
            loop {
                let r = s.step(&mut buf)?;
                let frames = buf.len() / channels.max(1) as usize;
                let flush = matches!(r, Step::Wrapped | Step::End) || frames >= CHUNK_FRAMES;
                if flush && !buf.is_empty() {
                    let samples = if channels == 4 { downmix_quad(&std::mem::take(&mut buf)) } else { std::mem::take(&mut buf) };
                    let m = Msg { samples, wrap };
                    wrap = false;
                    if tx.send(m).is_err() {
                        return Ok(());
                    }
                }
                match r {
                    Step::Wrapped => wrap = true,
                    Step::End => return Ok(()),
                    Step::Frames(_) => {}
                }
            }
        };
        if let Err(e) = run() {
            *sh.failed.lock().unwrap() = Some(e);
        }
        sh.done.store(true, Ordering::Relaxed);
    });
    if let Err(e) = spawned {
        *shared.failed.lock().unwrap() = Some(format!("cannot start the decode thread: {e}"));
    }
    (MusicSource { rx, cur: Vec::new(), idx: 0, channels: out_channels(channels), rate, silence: 0, shared: shared.clone() }, shared, ())
}

// ---------------------------------------------------------------------------------------------------------------------------
// What plays when
// ---------------------------------------------------------------------------------------------------------------------------

#[derive(Clone)]
struct TrackSpec {
    path: String,
    channels: u16,
    rate: u32,
}

/// What an assignment says the music is.
#[derive(Clone, Debug, PartialEq)]
struct Assign {
    /// BGM row id
    bgm: u32,
    /// the game's null track: silence
    silence: bool,
    proof: String,
    source: String,
    /// "phase row" or "event <call> + <after> s" (journal)
    what: String,
}

/// Builds the assignments of the index for the phases of the combat pack: the phase rows (from the start of their phase) and the events
/// (`after` seconds from a `call` of the phase's timeline), sorted by (phase, time). A row with no music (`none`), a track whose file is not
/// in the pack, a phase or a `call` the combat pack does not have: left out, with a journal line (nothing is invented).
fn build_instants(m: &xivsim_pack::audio::Music, phases: &[PhaseTimes], tracks: &HashMap<u32, TrackSpec>) -> Vec<Instant> {
    let mut v = Vec::new();
    for p in &m.phase {
        if p.proof == "none" || p.bgm == 0 {
            continue;
        }
        let Some(idx) = phases.iter().position(|x| x.id == p.phase) else {
            debug!("XIVSIM_AUDIO music: phase row {:?} is not a phase of the combat pack: left out", p.phase);
            continue;
        };
        if !tracks.contains_key(&p.bgm) {
            debug!("XIVSIM_AUDIO music: phase {} bgm {} has no file in the audio pack: left out", p.phase, p.bgm);
            continue;
        }
        let assign = Assign { bgm: p.bgm, silence: false, proof: p.proof.clone(), source: p.source.clone(), what: format!("phase {} row", p.phase) };
        v.push(Instant { phase: idx, t: f64::NEG_INFINITY, g: phases[idx].pull_offset, assign });
    }
    for e in &m.event {
        let Some(idx) = phases.iter().position(|x| x.id == e.phase) else {
            debug!("XIVSIM_AUDIO music: event in phase {:?} is not a phase of the combat pack: left out", e.phase);
            continue;
        };
        let Some((_, t0)) = phases[idx].calls.iter().find(|(c, _)| *c == e.at) else {
            warn!("XIVSIM_AUDIO music: event {:?} + {} s of phase {}: the phase's timeline has no entry {:?}: left out", e.at, e.after, e.phase, e.at);
            continue;
        };
        if !e.silence && !tracks.contains_key(&e.bgm) {
            debug!("XIVSIM_AUDIO music: event {:?} of phase {} bgm {} has no file in the audio pack: left out", e.at, e.phase, e.bgm);
            continue;
        }
        let assign = Assign { bgm: e.bgm, silence: e.silence, proof: e.proof.clone(), source: e.source.clone(), what: format!("event {} {:+} s in phase {}", e.at, e.after, e.phase) };
        v.push(Instant { phase: idx, t: t0 + e.after, g: phases[idx].pull_offset + t0 + e.after, assign });
    }
    v.sort_by(|a, b| a.phase.cmp(&b.phase).then(a.t.total_cmp(&b.t)));
    v
}

/// An assignment placed on the run's clock: phase index, then time in the phase (seconds; `-inf` = from the start of the phase).
#[derive(Clone, Debug)]
struct Instant {
    phase: usize,
    t: f64,
    /// the same moment on the fight's clock (the phase's `pull_offset` + its time: the pull time the view shows)
    g: f64,
    assign: Assign,
}

/// What `MusicRt::arm` needs to know of each phase of the combat pack, in order: its id, where it starts on the fight's clock
/// (`pull_offset`) and the `call` of each timeline entry with its time.
pub struct PhaseTimes {
    pub id: String,
    pub pull_offset: f64,
    pub calls: Vec<(String, f64)>,
}

enum Voice {
    Device(MusicVoice),
    /// journal only: the source is pulled at the pace of a sound card, nothing is heard
    Null(MusicSource),
}

struct Playing {
    bgm: u32,
    voice: Voice,
    shared: Arc<Shared>,
    gain: f32,
    target: f32,
    loops_seen: u32,
    underruns_seen: u32,
    info_seen: bool,
    failed_seen: bool,
    /// seconds the stream has played (the main thread's clock, still while paused) since it began, from `shared.start_frame`
    played: f64,
    /// the file's sample rate
    rate: u32,
    /// what the main thread runs each frame to feed the stream (web only; natively a thread does)
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pump: Pump,
}

impl Playing {
    /// Seconds between where this stream is and where a track `elapsed` seconds after it began would be (the loop folded in, once the
    /// file's end and loop are known; the file's rate is the stream's).
    fn gap_secs(&self, elapsed: f64) -> f64 {
        let rate = f64::from(self.rate);
        let info = self.shared.info.lock().ok().and_then(|g| g.clone());
        let (end, loop_start) = info.map(|i| (i.loop_end_frame.unwrap_or(i.frames), i.loop_start_frame)).unwrap_or((u64::MAX, None));
        let have = self.shared.start_frame.load(Ordering::Relaxed) + (self.played * rate).round() as u64;
        let want = (elapsed * rate).round() as u64;
        let d = gap_frames(place_at(have, end, loop_start), place_at(want, end, loop_start), end, loop_start);
        if d == u64::MAX {
            f64::INFINITY
        } else {
            d as f64 / rate
        }
    }

    /// The stream produces sound: the fade-in counts from here. Natively at once; on the web the file has to be read and its Ogg
    /// opened first (seconds on a slow link), and the fade-in does not run over that silence.
    fn begun(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            self.shared.info.lock().map(|i| i.is_some()).unwrap_or(true)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            true
        }
    }
}

/// The music state of the fight.
#[derive(Default)]
pub struct MusicRt {
    tracks: HashMap<u32, TrackSpec>,
    /// every assignment, sorted by (phase, time)
    instants: Vec<Instant>,
    dir: String,
    cur: Option<Playing>,
    old: Vec<Playing>,
    last_phase: Option<String>,
    paused: bool,
    pub ready: bool,
}

/// What `audio::drive_inner` hands over each frame.
pub struct Ctx<'a> {
    pub phase: &'a str,
    /// index of the phase in the combat pack
    pub phase_idx: usize,
    /// phase time, seconds (journal)
    pub t: f64,
    /// the fight's clock: `pull_offset` of the view + `t` (the clock the assignments are placed on)
    pub g: f64,
    /// the fight's clock jumped since the last frame (a seek, a rewind, a retry: not the running of time)
    pub jumped: bool,
    pub ended: bool,
    pub paused: bool,
    pub enabled: bool,
    pub volume: f32,
    pub dt: f32,
    /// `XIVSIM_AUDIO_DEVICE=0`
    pub null_device: bool,
    /// the output device is still opening (its own thread): a track that wants to start waits for it
    pub opening: bool,
}

impl MusicRt {
    /// Reads the `[music]` index; `ready` is false when it has nothing to play (the rest of the module then costs nothing).
    pub fn arm(&mut self, pack: &AudioPack, dir: &str, phases: &[PhaseTimes]) {
        let Some(m) = pack.index.music.as_ref() else { return };
        self.dir = dir.to_string();
        for t in &m.track {
            if t.encoding.starts_with("0x200") && pack.has_file(&t.path) {
                self.tracks.insert(t.bgm, TrackSpec { path: t.path.clone(), channels: t.channels as u16, rate: t.frequency });
            }
        }
        self.instants = build_instants(m, phases, &self.tracks);
        self.ready = !self.tracks.is_empty() && !self.instants.is_empty();
        if self.ready {
            let n: Vec<_> = self
                .instants
                .iter()
                .map(|i| {
                    let a = &i.assign;
                    let what = if a.silence { format!("silence (bgm {})", a.bgm) } else { format!("bgm {}", a.bgm) };
                    let at = if i.t == f64::NEG_INFINITY { "from the start".to_string() } else { format!("at {:.2} s", i.t) };
                    format!("{} {at}: {what} ({})", phases[i.phase].id, a.proof)
                })
                .collect();
            info!("XIVSIM_AUDIO music: {} tracks present, assignments {}", self.tracks.len(), n.join("; "));
        }
    }

    /// The assignment in force at `(phase, t)`: the last one at or before it. `None` before the first.
    fn state_at(&self, phase: usize, t: f64) -> Option<usize> {
        self.instants.iter().rposition(|i| i.phase < phase || (i.phase == phase && i.t <= t))
    }

    /// Seconds into the track in force (assignment `state`) at the fight's clock `g`: since the first of the assignments in a row that
    /// name this same track (the track goes on through them, it is not restarted), at least 0. The file's loop is applied by
    /// [`place_at`] once the file is open.
    fn elapsed_at(&self, state: usize, g: f64) -> f64 {
        let bgm = self.instants[state].assign.bgm;
        let mut first = state;
        while first > 0 && !self.instants[first - 1].assign.silence && self.instants[first - 1].assign.bgm == bgm {
            first -= 1;
        }
        (g - self.instants[first].g).max(0.0)
    }

    /// True when a track is, or would be, playing at this moment (so the output device is worth opening).
    pub fn has_target(&self, phase: usize, t: f64) -> bool {
        self.state_at(phase, t).is_some_and(|i| !self.instants[i].assign.silence)
    }

    /// Everything stops at once (end of the run, music switched off).
    pub fn stop_all(&mut self) {
        self.cur = None;
        self.old.clear();
    }

    /// One frame.
    pub fn step(&mut self, c: &Ctx, out: Option<&Out>) {
        if !self.ready {
            return;
        }
        // --- off: switched off, or the run is over -----------------------------------------------------------------------
        if c.ended || !c.enabled {
            if self.cur.is_some() || !self.old.is_empty() {
                debug!("XIVSIM_AUDIO t={:.3} music stop ({})", c.t, if c.ended { "end of the run" } else { "music switched off or at volume 0" });
                self.stop_all();
            }
            self.last_phase = None;
            return;
        }
        // --- which track: the last assignment before this moment ---------------------------------------------------------------
        let state = self.state_at(c.phase_idx, c.t);
        let phase_changed = self.last_phase.as_deref() != Some(c.phase);
        if phase_changed {
            self.last_phase = Some(c.phase.to_string());
            // a phase that sets nothing of its own before this moment: what plays goes on (said once per phase, with the origin)
            match state.map(|i| &self.instants[i]) {
                Some(i) if i.phase != c.phase_idx => debug!(
                    "XIVSIM_AUDIO t={:.3} music keep {} through phase {} (last assignment: {}, proof {}: {}; nothing invented)",
                    c.t,
                    if i.assign.silence { "silence".to_string() } else { format!("bgm {}", i.assign.bgm) },
                    c.phase,
                    i.assign.what,
                    i.assign.proof,
                    i.assign.source
                ),
                None => debug!("XIVSIM_AUDIO t={:.3} music none in phase {} (nothing assigned before this moment, none in progress)", c.t, c.phase),
                _ => {}
            }
        }
        let want = state.map(|i| self.instants[i].assign.clone());
        let playing = self.cur.as_ref().map(|p| p.bgm);
        match &want {
            Some(a) if !a.silence => {
                // where the track stands at this moment of the fight, seconds since it began
                let elapsed = state.map(|i| self.elapsed_at(i, c.g)).unwrap_or(0.0);
                if playing != Some(a.bgm) {
                    self.start(a, elapsed, c, out);
                } else if c.jumped && self.cur.as_ref().is_some_and(|p| p.gap_secs(elapsed) > NEAR_SECS) {
                    // the same track, but the jump put it elsewhere: it is repositioned (the old voice fades out)
                    self.start(a, elapsed, c, out);
                }
            }
            // silence, or nothing assigned (a rewind before the first assignment): what plays fades out, once
            _ => {
                if let Some(mut o) = self.cur.take() {
                    o.target = 0.0;
                    match &want {
                        Some(a) => debug!(
                            "XIVSIM_AUDIO t={:.3} music silence (bgm {}, the game's null track) in phase {}: bgm {} fades out over {FADE_SECS} s (engine choice) -> proof {}: {} ({})",
                            c.t, a.bgm, c.phase, o.bgm, a.proof, a.source, a.what
                        ),
                        None => debug!("XIVSIM_AUDIO t={:.3} music stop in phase {}: nothing assigned before this moment, bgm {} fades out", c.t, c.phase, o.bgm),
                    }
                    self.old.push(o);
                }
            }
        }
        // --- pause ---------------------------------------------------------------------------------------------------------
        if c.paused != self.paused {
            self.paused = c.paused;
            for p in self.cur.iter().chain(self.old.iter()) {
                if let Voice::Device(v) = &p.voice {
                    v.pause(c.paused);
                }
            }
            debug!("XIVSIM_AUDIO t={:.3} music {}", c.t, if c.paused { "paused" } else { "resumed" });
        }
        // --- fades, volumes, the journal of loops, null output ----------------------------------------------------------------
        let dt = if c.paused { 0.0 } else { c.dt.min(0.1) };
        let step = dt / FADE_SECS;
        let mut gone = Vec::new();
        for (i, p) in self.old.iter_mut().enumerate() {
            p.gain = (p.gain - step).max(0.0);
            if p.gain <= 0.0 {
                gone.push(i);
            }
        }
        for i in gone.into_iter().rev() {
            let p = self.old.remove(i);
            debug!("XIVSIM_AUDIO t={:.3} music fade-out done bgm {}", c.t, p.bgm);
        }
        if let Some(p) = self.cur.as_mut() {
            let before = p.gain;
            p.gain = (p.gain + if p.begun() { step } else { 0.0 }).min(1.0);
            if before < 1.0 && p.gain >= 1.0 {
                debug!("XIVSIM_AUDIO t={:.3} music fade-in done bgm {}", c.t, p.bgm);
            }
        }
        for p in self.cur.iter_mut().chain(self.old.iter_mut()) {
            p.target = c.volume;
            Self::service(p, c, dt);
        }
    }

    fn start(&mut self, a: &Assign, elapsed: f64, c: &Ctx, out: Option<&Out>) {
        let bgm = a.bgm;
        let Some(spec) = self.tracks.get(&bgm).cloned() else { return };
        let basis = match a.proof.as_str() {
            "replay" | "table" => format!("proof {} ({}): {}", a.proof, a.what, a.source),
            _ => format!("proof {} ({}; NOT proven by the game files: a choice deduced from {}, replaceable by a replay)", a.proof, a.what, a.source),
        };
        // the previous track fades out
        let had = self.cur.take();
        let from = had.as_ref().map(|p| p.bgm);
        if let Some(mut o) = had {
            o.target = 0.0;
            self.old.push(o);
        }
        let path = format!("{}/game/{}", self.dir, spec.path);
        if c.opening {
            return;
        }
        if !c.null_device && out.is_none() {
            debug!("XIVSIM_AUDIO t={:.3} music bgm {bgm} {} not started: no output device", c.t, spec.path);
            return;
        }
        let (src, shared, pump) = spawn(path, spec.channels, spec.rate, elapsed);
        let voice = if c.null_device {
            Voice::Null(src)
        } else {
            match out.and_then(|o| o.play_music(src, 0.0)) {
                Some(v) => {
                    // a voice made while the combat is paused starts paused (the pause is only applied on a change)
                    if self.paused {
                        v.pause(true);
                    }
                    Voice::Device(v)
                }
                None => return,
            }
        };
        match from {
            Some(f) if f == bgm => track_line!("XIVSIM_AUDIO t={:.3} music seek bgm {bgm}: restarts {elapsed:.3} s into the track (fight clock {:.3} s) in phase {}: {} -> {basis}", c.t, c.g, c.phase, spec.path),
            Some(f) => track_line!("XIVSIM_AUDIO t={:.3} music crossfade bgm {f} -> {bgm} over {FADE_SECS} s (engine choice), {elapsed:.3} s into the track, in phase {}: {} -> {basis}", c.t, c.phase, spec.path),
            None => track_line!("XIVSIM_AUDIO t={:.3} music start bgm {bgm} fade-in {FADE_SECS} s (engine choice), {elapsed:.3} s into the track, in phase {}: {} -> {basis}", c.t, c.phase, spec.path),
        }
        self.cur = Some(Playing { bgm, voice, shared, gain: 0.0, target: c.volume, loops_seen: 0, underruns_seen: 0, info_seen: false, failed_seen: false, played: 0.0, rate: spec.rate, pump });
    }

    /// Volume, null-output pacing, the web's decoding, and the journal lines from the decode thread.
    fn service(p: &mut Playing, c: &Ctx, dt: f32) {
        #[cfg(target_arch = "wasm32")]
        p.pump.pump();
        if p.begun() {
            p.played += f64::from(dt);
        }
        let vol = (p.target * p.gain).clamp(0.0, 1.0);
        match &mut p.voice {
            Voice::Device(v) => v.set_volume(vol),
            Voice::Null(s) => s.pull((dt * s.rate as f32) as usize),
        }
        if !p.info_seen {
            if let Some(i) = p.shared.info.lock().ok().and_then(|g| g.clone()) {
                p.info_seen = true;
                track_line!(
                    "XIVSIM_AUDIO t={:.3} music bgm {} stream: {} frames ({:.3} s), loop {}",
                    c.t,
                    p.bgm,
                    i.frames,
                    i.frames as f64 / 44_100.0,
                    match (i.loop_start_frame, i.loop_end_frame) {
                        (Some(a), Some(b)) => format!("frames {a}..{b} (resumes from the granule of the page before the loop page{})", if i.loop_inside_packet { ", inside a packet" } else { "" }),
                        _ => format!("none ({})", i.loop_note.as_deref().unwrap_or("the file has no loop")),
                    }
                );
            }
        }
        let n = p.shared.loops.load(Ordering::Relaxed);
        while p.loops_seen < n {
            p.loops_seen += 1;
            debug!("XIVSIM_AUDIO t={:.3} music loop #{} bgm {}", c.t, p.loops_seen, p.bgm);
        }
        let u = p.shared.underruns.load(Ordering::Relaxed);
        if u > p.underruns_seen {
            // the first frames of a track wait for the decode thread (it opens the file): said once with the count so far
            if p.underruns_seen > 0 || u > 4096 {
                debug!("XIVSIM_AUDIO t={:.3} music bgm {} underrun: {} frames of silence so far (the decode thread was behind)", c.t, p.bgm, u);
            }
            p.underruns_seen = u;
        }
        if !p.failed_seen {
            if let Some(e) = p.shared.failed.lock().ok().and_then(|g| g.clone()) {
                p.failed_seen = true;
                warn!("XIVSIM_AUDIO music bgm {} stopped: {e}", p.bgm);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn packs() -> Vec<(String, xivsim_pack::audio::AudioPack, PathBuf)> {
        ["tea-audio", "dsr-audio"]
            .iter()
            .filter_map(|n| {
                let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs").join(n);
                let p = xivsim_pack::audio::load_dir(&root).ok()?;
                (p.index.music.is_some() && !p.present.is_empty()).then(|| (n.to_string(), p, root))
            })
            .collect()
    }

    fn full_decode(t: &Arc<Track>) -> (Vec<f32>, u32) {
        let mut s = Stream::new(t.clone(), false);
        let mut out = Vec::new();
        while let Step::Frames(_) = s.step(&mut out).unwrap() {}
        (out, s.drift)
    }

    /// The real files (game files, not in git; skipped when absent): every track decodes whole, its length is the last granule
    /// (= ffprobe's duration), no packet drifts from its page's granule, and the loop start is the start of an Ogg page.
    #[test]
    fn every_real_track_decodes_to_its_last_granule_and_loops_on_a_page() {
        let mut n = 0;
        for (name, pack, root) in packs() {
            for t in &pack.index.music.as_ref().unwrap().track {
                let Ok(bytes) = std::fs::read(root.join("game").join(&t.path)) else { continue };
                let scd = xivsim_xivformats::scd::ScdFile::parse(&bytes).unwrap();
                let e = scd.entries.iter().find(|e| e.codec == xivsim_xivformats::scd::Codec::Vorbis).unwrap();
                let ogg = e.vorbis_ogg().unwrap();
                let header_len = ogg.len() - e.data.len();
                let track = Arc::new(Track::open(&ogg, header_len, e.vorbis_loop().map(|l| (l.start_byte, l.end_byte))).unwrap());
                assert_eq!((track.channels as u32, track.rate), (t.channels, t.frequency), "{name} {}", t.path);
                // the index and the file agree on the loop
                assert_eq!(e.vorbis_loop().map(|l| (l.start_byte as u64, l.end_byte as u64)), Some((t.loop_start_byte, t.loop_end_byte)).filter(|l| *l != (0, 0)), "{name} {}", t.path);
                assert_eq!(t.loop_end_byte, t.stream_bytes);
                if t.loop_end_byte != 0 {
                    assert!(track.is_page_start(header_len + t.loop_start_byte as usize), "{name} {}: loop start is not a page start", t.path);
                    assert!(track.loop_point.is_some(), "{name} {}: {:?}", t.path, track.loop_note);
                }
                let (pcm, drift) = full_decode(&track);
                let frames = pcm.len() / track.channels as usize;
                // end_frame = the last page's granule
                let last = track.pages.last().unwrap().granule as u64;
                assert_eq!(frames as u64, last, "{name} {}: decoded {frames} frames, last granule {last}", t.path);
                assert_eq!(drift, 0, "{name} {}", t.path);
                assert!(pcm.iter().any(|s| s.abs() > 0.01), "{name} {}: silent", t.path);
                n += 1;
                eprintln!("{name} {}: {frames} frames = {:.3} s, loop {:?}", t.path, frames as f64 / track.rate as f64, track.loop_point.map(|l| l.start_frame));
            }
        }
        eprintln!("{n} tracks decoded");
    }

    /// The loop resumes exactly: after the wrap, the samples are those of a continuous decode from the page-before granule, bit
    /// for bit (10 tracks).
    #[test]
    fn the_loop_resumes_exactly() {
        for (name, pack, root) in packs() {
            for t in &pack.index.music.as_ref().unwrap().track {
                if t.loop_end_byte == 0 {
                    continue;
                }
                let Ok(bytes) = std::fs::read(root.join("game").join(&t.path)) else { continue };
                let track = Arc::new(open_scd(&bytes).unwrap());
                let lp = track.loop_point.unwrap();
                let (cont, _) = full_decode(&track);
                let ch = track.channels as usize;
                let mut s = Stream::new(track.clone(), true);
                let mut out = Vec::new();
                loop {
                    if s.step(&mut out).unwrap() == Step::Wrapped {
                        break;
                    }
                }
                let before = out.len();
                // two seconds after the wrap
                while out.len() - before < 88_200 * ch {
                    s.step(&mut out).unwrap();
                }
                let n = (out.len() - before).min(cont.len() - lp.start_frame as usize * ch);
                assert!(n > 0);
                assert_eq!(&out[before..before + n], &cont[lp.start_frame as usize * ch..lp.start_frame as usize * ch + n], "{name} {}: the loop is not exact", t.path);
                eprintln!("{name} {}: loop exact over {} frames from frame {} (page inside a packet: {})", t.path, n / ch, lp.start_frame, lp.page_inside_packet);
            }
        }
    }

    /// `(call, t)` of every entry of the combat pack's `phases/<phase>/timeline.toml` (read only; `None` when the pack is absent).
    fn combat_calls(fight: &str, phase: &str) -> Option<Vec<(String, f64)>> {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs").join(fight).join("phases").join(phase).join("timeline.toml");
        let t: toml::Table = std::fs::read_to_string(p).ok()?.parse().ok()?;
        Some(
            t.get("entry")?
                .as_array()?
                .iter()
                .filter_map(|e| Some((e.get("call")?.as_str()?.to_string(), e.get("t")?.as_float().or_else(|| e.get("t")?.as_integer().map(|i| i as f64))?)))
                .collect(),
        )
    }

    fn rt_for(pack: &AudioPack, phases: &[PhaseTimes]) -> MusicRt {
        let m = pack.index.music.as_ref().unwrap();
        let tracks: HashMap<u32, TrackSpec> = m
            .track
            .iter()
            .filter(|t| t.encoding.starts_with("0x200"))
            .map(|t| (t.bgm, TrackSpec { path: t.path.clone(), channels: t.channels as u16, rate: t.frequency }))
            .collect();
        MusicRt { instants: build_instants(m, phases, &tracks), tracks, ..Default::default() }
    }

    /// TEA's schedule, from the real index (only needs `index.toml` and the combat pack's timelines, not the game files): every event
    /// names a `call` the phase's timeline has, and the state at each moment is the replay's (docs/tech/audio.md 7.1 bis).
    #[test]
    fn tea_schedule_follows_the_replays_and_every_event_names_a_timeline_entry() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea-audio");
        let Ok(pack) = xivsim_pack::audio::load_dir(&root) else { return };
        let ids = ["p1", "p2", "p3", "p4"];
        let mut phases = Vec::new();
        for id in ids {
            let Some(calls) = combat_calls("tea", id) else { return };
            phases.push(PhaseTimes { id: id.to_string(), pull_offset: 0.0, calls });
        }
        let m = pack.index.music.as_ref().unwrap();
        for e in &m.event {
            let i = phases.iter().position(|p| p.id == e.phase).unwrap_or_else(|| panic!("event of unknown phase {}", e.phase));
            assert!(phases[i].calls.iter().any(|(c, _)| *c == e.at), "event {:?} of {}: no such entry in the timeline", e.at, e.phase);
        }
        assert_eq!(m.event.len(), 5, "the five replay events of TEA");
        let rt = rt_for(&pack, &phases);
        assert_eq!(rt.instants.len(), 6, "p1 row + 5 events");
        let call = |ph: usize, k: &str| phases[ph].calls.iter().find(|(c, _)| c == k).unwrap().1;
        let bgm = |ph: usize, t: f64| rt.state_at(ph, t).map(|i| (rt.instants[i].assign.bgm, rt.instants[i].assign.silence));
        let (jk, sc, fw) = (call(1, "j_kick"), call(2, "stasis_cast"), call(3, "fw_cast"));
        // P1, then P2 until the J Kick: 706 (the instance's own music)
        assert_eq!(bgm(0, 0.0), Some((706, false)));
        assert_eq!(bgm(1, 0.0), Some((706, false)));
        assert_eq!(bgm(1, jk - 0.01), Some((706, false)));
        assert_eq!(bgm(1, jk), Some((723, false)));
        // P3 starts on 723; Temporal Stasis has its own track from cast + 7.98 s, and P3's music from + 18.08 s
        assert_eq!(bgm(2, 0.0), Some((723, false)));
        assert_eq!(bgm(2, sc + 7.97), Some((723, false)));
        assert_eq!(bgm(2, sc + 7.98), Some((724, false)));
        assert_eq!(bgm(2, sc + 18.07), Some((724, false)));
        assert_eq!(bgm(2, sc + 18.08), Some((725, false)));
        // P4: the null track (silence) then 726, both before the sim's P4 tick 0: P4 starts on 726
        assert_eq!(bgm(3, fw - 64.97), Some((713, true)));
        assert_eq!(bgm(3, fw - 61.95), Some((726, false)));
        assert_eq!(bgm(3, 0.0), Some((726, false)));
        // a run started in the middle of P3 (before the stasis) plays 723
        assert!(rt.has_target(2, 0.0) && !rt.has_target(3, fw - 63.0));
    }

    /// The rules on a made-up index: order by (phase, time), a negative offset, silence, a call the timeline lacks (left out), a row
    /// with no music (assigns nothing), a track whose file is absent (left out).
    #[test]
    fn assignments_are_ordered_by_phase_and_time() {
        use xivsim_pack::audio::{Music, MusicEvent, MusicPhase, MusicTrack};
        let track = |bgm| MusicTrack { bgm, role: "phase".into(), path: format!("music/{bgm}.scd"), size: 1, encoding: "0x2003".into(), channels: 2, frequency: 44100, stream_bytes: 10, loop_start_byte: 0, loop_end_byte: 10 };
        let ev = |phase: &str, at: &str, after: f64, bgm, silence| MusicEvent { phase: phase.into(), at: at.into(), after, bgm, silence, proof: "replay".into(), source: "test".into() };
        let m = Music {
            territory: 0,
            territory_bgm_raw: 0,
            territory_situation_bgm: vec![],
            content_finder_condition: 0,
            instance_content: 0,
            instance_bgm: 1,
            win_bgm: 0,
            track: vec![track(1), track(2), track(3)],
            phase: vec![
                MusicPhase { phase: "a".into(), bgm: 1, proof: "table".into(), source: "t".into() },
                MusicPhase { phase: "b".into(), bgm: 0, proof: "none".into(), source: "t".into() },
                MusicPhase { phase: "c".into(), bgm: 9, proof: "secondary".into(), source: "no file".into() },
            ],
            event: vec![ev("b", "go", 5.0, 2, false), ev("b", "go", -20.0, 0, true), ev("b", "missing", 0.0, 3, false), ev("c", "go", 0.0, 3, false)],
            maprange: vec![],
        };
        let phases = vec![
            PhaseTimes { id: "a".into(), pull_offset: 0.0, calls: vec![] },
            PhaseTimes { id: "b".into(), pull_offset: 100.0, calls: vec![("go".into(), 30.0)] },
            PhaseTimes { id: "c".into(), pull_offset: 200.0, calls: vec![("go".into(), 1.0)] },
        ];
        let tracks: HashMap<u32, TrackSpec> = [1u32, 2, 3].iter().map(|b| (*b, TrackSpec { path: format!("music/{b}.scd"), channels: 2, rate: 44100 })).collect();
        let rt = MusicRt { instants: build_instants(&m, &phases, &tracks), tracks, ..Default::default() };
        // kept: a row, the silence (b, 10 s), the track 2 (b, 35 s), c's event (3); left out: b's none row, c's row (no file 9), "missing"
        assert_eq!(rt.instants.len(), 4);
        let at = |p, t| rt.state_at(p, t).map(|i| (rt.instants[i].assign.bgm, rt.instants[i].assign.silence));
        assert_eq!(at(0, 0.0), Some((1, false)));
        assert_eq!(at(1, 0.0), Some((1, false)), "a phase with no row of its own keeps the music");
        assert_eq!(at(1, 10.0), Some((0, true)));
        assert_eq!(at(1, 34.9), Some((0, true)));
        assert_eq!(at(1, 35.0), Some((2, false)));
        assert_eq!(at(2, 0.9), Some((2, false)));
        assert_eq!(at(2, 1.0), Some((3, false)));
        // a rewind into an earlier phase: its state, not the later one
        assert_eq!(at(0, 500.0), Some((1, false)));
        assert!(rt.has_target(1, 0.0) && !rt.has_target(1, 20.0));
    }

    /// The position of a track in the file, from the time since it began: first play, after one and several loops, at the end, and
    /// the file with no loop (over) or with a loop that is not before its end (nothing invented: no loop).
    #[test]
    fn place_follows_the_loop_of_the_file() {
        // a 1000-frame file whose loop resumes at 400
        let at = |e| place_at(e, 1000, Some(400));
        assert_eq!(at(0), Place::At(0));
        assert_eq!(at(250), Place::At(250));
        assert_eq!(at(999), Place::At(999));
        assert_eq!(at(1000), Place::At(400), "the end wraps to the loop start");
        assert_eq!(at(1150), Place::At(550), "one loop and 150 frames");
        assert_eq!(at(1000 + 600 * 3 + 50), Place::At(450), "three loops and 50 frames");
        assert_eq!(place_at(999, 1000, None), Place::At(999));
        assert_eq!(place_at(1000, 1000, None), Place::Over);
        assert_eq!(place_at(5000, 1000, Some(1000)), Place::Over, "a loop that starts at the end is not a loop");
    }

    #[test]
    fn gap_is_taken_across_the_wrap_inside_the_loop_only() {
        let gap = |a, b| gap_frames(a, b, 1000, Some(400));
        assert_eq!(gap(Place::At(100), Place::At(130)), 30);
        assert_eq!(gap(Place::At(990), Place::At(410)), 20, "close across the wrap");
        assert_eq!(gap(Place::At(100), Place::At(990)), 890, "before the loop region: no wrap");
        assert_eq!(gap(Place::Over, Place::Over), 0);
        assert_eq!(gap(Place::Over, Place::At(1)), u64::MAX);
        assert_eq!(gap_frames(Place::At(10), Place::At(900), 1000, None), 890);
    }

    /// The music state at a jump of the fight's clock, on a timeline of three phases (starting at 0, 100 and 200 s of the fight):
    /// track 1 from the start (the phase b row names it again: it goes on), track 2 at 30 s of b, track 3 at 5 s of c.
    #[test]
    fn a_jump_puts_the_track_where_the_fight_would_have_it() {
        let ins = |phase, t: f64, g: f64, bgm, silence| Instant {
            phase,
            t,
            g,
            assign: Assign { bgm, silence, proof: "replay".into(), source: "test".into(), what: "test".into() },
        };
        let rt = MusicRt {
            instants: vec![ins(0, f64::NEG_INFINITY, 0.0, 1, false), ins(1, f64::NEG_INFINITY, 100.0, 1, false), ins(1, 30.0, 130.0, 2, false), ins(2, 5.0, 205.0, 3, false)],
            ..Default::default()
        };
        let pull = [0.0, 100.0, 200.0];
        // (bgm, seconds into it) at phase `p`, time `t` of the phase
        let at = |p: usize, t: f64| rt.state_at(p, t).map(|i| (rt.instants[i].assign.bgm, rt.elapsed_at(i, pull[p] + t)));
        let near = |a: Option<(u32, f64)>, b: (u32, f64)| a.is_some_and(|a| a.0 == b.0 && (a.1 - b.1).abs() < 1e-9);
        // a jump inside the first play
        assert!(near(at(0, 12.0), (1, 12.0)));
        // the start of the next phase names the same track: not restarted, its time goes on from the first row
        assert!(near(at(1, 0.0), (1, 100.0)));
        // just before and just after the change of track
        assert!(near(at(1, 29.99), (1, 129.99)));
        assert!(near(at(1, 30.0), (2, 0.0)));
        assert!(near(at(1, 30.5), (2, 0.5)));
        // a start in the middle of a phase
        assert!(near(at(1, 50.0), (2, 20.0)));
        assert!(near(at(2, 4.9), (2, 74.9)));
        assert!(near(at(2, 5.0), (3, 0.0)));
        // a jump back before the change: the earlier track, at its own time
        assert!(near(at(0, 3.0), (1, 3.0)));
        // a jump back before the first assignment of a timeline that begins later: nothing assigned
        let late = MusicRt { instants: vec![ins(0, 10.0, 10.0, 1, false)], ..Default::default() };
        assert!(late.state_at(0, 5.0).is_none());
        assert_eq!(late.elapsed_at(late.state_at(0, 12.5).unwrap(), 12.5), 2.5);
        // silence in between ends the run: the same track after it begins again
        let gap = MusicRt { instants: vec![ins(0, 0.0, 0.0, 1, false), ins(0, 10.0, 10.0, 0, true), ins(0, 20.0, 20.0, 1, false)], ..Default::default() };
        assert_eq!(gap.elapsed_at(gap.state_at(0, 25.0).unwrap(), 25.0), 5.0);
        // a jump back to a time before the first assignment never gives a negative time
        assert_eq!(rt.elapsed_at(0, -3.0), 0.0);
    }

    /// Keep or reposition: a stream that is where the jump wants it (a small jump, a pause) is left alone; a far one, a wrap included.
    #[test]
    fn a_small_jump_is_kept_and_a_far_one_repositions() {
        let (_tx, rx) = std::sync::mpsc::sync_channel::<Msg>(1);
        let shared = Arc::new(Shared::default());
        // 10 s file at 100 Hz, loop 4 s..10 s
        *shared.info.lock().unwrap() = Some(Info { frames: 1000, loop_start_frame: Some(400), loop_end_frame: Some(1000), loop_inside_packet: false, loop_note: None });
        let src = MusicSource { rx, cur: Vec::new(), idx: 0, channels: 2, rate: 100, silence: 0, shared: shared.clone() };
        let mut p = Playing {
            bgm: 1,
            voice: Voice::Null(src),
            shared,
            gain: 1.0,
            target: 1.0,
            loops_seen: 0,
            underruns_seen: 0,
            info_seen: false,
            failed_seen: false,
            played: 2.0,
            rate: 100,
            pump: (),
        };
        assert!(p.gap_secs(2.0) < 1e-9, "a pause and resume: the same place");
        assert!(p.gap_secs(2.5) <= NEAR_SECS, "a small jump forward");
        assert!(p.gap_secs(1.6) <= NEAR_SECS, "a small jump back");
        assert!(p.gap_secs(8.0) > NEAR_SECS, "a far jump forward");
        assert!(p.gap_secs(0.0) > NEAR_SECS, "a far jump back");
        // after a wrap: 12 s into the track is 6 s into the file (4 + (12 - 4) % 6 = 6): far from 2 s, close to 6.2
        assert!((p.gap_secs(12.0) - 4.0).abs() < 1e-9);
        // near the end of the file, a position just after the wrap is close
        p.played = 9.8;
        assert!((p.gap_secs(10.3) - 0.5).abs() < 1e-9, "close across the wrap");
        // a stream that began from a seek: its start frame counts
        p.played = 1.0;
        p.shared.start_frame.store(500, Ordering::Relaxed);
        assert!(p.gap_secs(6.0) < 1e-9);
    }

    /// A seek resumes exactly: after `Stream::seek(F)` the samples are those of a continuous decode from frame F, bit for bit (real
    /// files, skipped when absent): the start of the file, inside it, around the loop start, and near the end.
    #[test]
    fn a_seek_resumes_exactly() {
        let mut n = 0;
        for (name, pack, root) in packs() {
            for t in &pack.index.music.as_ref().unwrap().track {
                let Ok(bytes) = std::fs::read(root.join("game").join(&t.path)) else { continue };
                let track = Arc::new(open_scd(&bytes).unwrap());
                let (cont, _) = full_decode(&track);
                let ch = track.channels as usize;
                let total = track.end_frame;
                let mut marks = vec![0, 1, 1500, 44_100, total / 3, total / 2, total - 6000];
                if let Some(lp) = track.loop_point {
                    marks.extend([lp.start_frame - 1, lp.start_frame, lp.start_frame + 1]);
                }
                for f in marks {
                    let mut s = Stream::new(track.clone(), false);
                    s.seek(f).unwrap();
                    let mut out = Vec::new();
                    while out.len() < 8192 * ch {
                        if s.step(&mut out).unwrap() == Step::End {
                            break;
                        }
                    }
                    let k = out.len().min(cont.len() - f as usize * ch);
                    assert!(k >= 4096 * ch, "{name} {}: only {k} samples after frame {f}", t.path);
                    assert_eq!(&out[..k], &cont[f as usize * ch..f as usize * ch + k], "{name} {}: the seek to frame {f} is not exact", t.path);
                    n += 1;
                }
                assert!(Stream::new(track.clone(), false).seek(total).is_err(), "a seek past the end is refused");
            }
        }
        eprintln!("{n} seeks compared with a continuous decode");
    }

    #[test]
    fn quad_tracks_fold_to_stereo_without_exceeding_full_scale() {
        assert_eq!(out_channels(4), 2);
        assert_eq!(out_channels(2), 2);
        let s = downmix_quad(&[1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        assert_eq!(s.len(), 6);
        assert!((s[0] - 1.0).abs() < 1e-6 && (s[1] - 1.0).abs() < 1e-6, "all channels at full scale give full scale: {s:?}");
        assert!((s[2] - 1.0 / (1.0 + std::f32::consts::FRAC_1_SQRT_2)).abs() < 1e-6 && s[3] == 0.0, "front left alone: {s:?}");
        assert!(s[4] > 0.0 && s[5] == 0.0, "rear left reaches the left side: {s:?}");
    }
}
