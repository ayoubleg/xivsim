//! The sound bank: the audio pack's index, and the decoding of one sound of a `.scd` on demand (a worker thread on the
//! desktop; the web has no source for the files yet), kept in a cache with a byte budget.
//!
//! What a sound is made of (`docs/tech/audio.md` §3): the sound table gives, for a sound number, its tracks, each naming
//! an audio entry. Rules of this lot, all labelled as engine choices where the file format does not prove more:
//! - a sound with several tracks plays its FIRST track only (simultaneous or successive play is not proven);
//! - a sound of kind 0x0C (tracks of 8 bytes, the extra bytes not interpreted) plays its first (track, entry) pair;
//! - the loop points (`LpSt` / `LpEd`, the entry's loop fields) are not used: no loop;
//! - the f32 at +8 of the sound record (probably a volume) is not applied;
//! - Vorbis entries are not decoded (no effect has one, `docs/tech/audio.md` §3): such a sound stays silent.

#![cfg_attr(target_arch = "wasm32", allow(dead_code))] // the web has no audio pack to read yet: the bank is never built there

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use xivsim_pack::audio::{AudioPack, C063Ref, EmitterSound};
use xivsim_xivformats::scd::{Codec, ScdFile, SoundKind};

/// Decoded clips kept at most (bytes of PCM); the least recently used go first.
pub const CACHE_BYTES: usize = 32 << 20;

/// One decoded sound: interleaved PCM i16 at the entry's own sample rate.
#[derive(Debug)]
pub struct Clip {
    pub channels: u16,
    /// as stored in the file (the game detunes some: 44 062, 47 990 ...)
    pub rate: u32,
    pub pcm: Vec<i16>,
    /// index of the audio entry played
    pub entry: usize,
    /// tracks the sound has (only the first one plays)
    pub tracks: usize,
    pub kind: SoundKind,
}

impl Clip {
    /// Samples per channel.
    pub fn frames(&self) -> usize {
        self.pcm.len() / self.channels.max(1) as usize
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / self.rate.max(1) as f64
    }
}

/// Why a sound has no clip.
#[derive(Debug, Clone, PartialEq)]
pub enum Skip {
    Missing(String),
    Parse(String),
    NoSuchSound(usize),
    EmptySound,
    EmptyEntry,
    Codec(String),
}

impl std::fmt::Display for Skip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Skip::Missing(e) => write!(f, "file not in the audio pack ({e})"),
            Skip::Parse(e) => write!(f, "unreadable: {e}"),
            Skip::NoSuchSound(n) => write!(f, "no sound {n} in the file"),
            Skip::EmptySound => write!(f, "empty sound (no track)"),
            Skip::EmptyEntry => write!(f, "empty audio entry"),
            Skip::Codec(c) => write!(f, "{c}"),
        }
    }
}

/// Decodes sound number `sound_no` of a `.scd` (the rules in the module doc).
pub fn decode_sound(bytes: &[u8], sound_no: usize) -> Result<Clip, Skip> {
    let scd = ScdFile::parse(bytes).map_err(|e| Skip::Parse(e.to_string()))?;
    let sound = scd.sounds.get(sound_no).ok_or(Skip::NoSuchSound(sound_no))?;
    let track = sound.tracks.first().ok_or(Skip::EmptySound)?;
    let entry = scd.entries.get(track.entry as usize).ok_or_else(|| Skip::Parse(format!("track names entry {}, the file has {}", track.entry, scd.entries.len())))?;
    let pcm = match entry.codec {
        Codec::MsAdpcm => entry.decode_adpcm().map_err(|e| Skip::Parse(e.to_string()))?,
        Codec::Empty => return Err(Skip::EmptyEntry),
        Codec::Vorbis => return Err(Skip::Codec("Ogg Vorbis entry: not decoded in this lot".into())),
        Codec::Other(c) => return Err(Skip::Codec(format!("codec {c}: not decoded"))),
    };
    Ok(Clip { channels: entry.channels as u16, rate: entry.sample_rate, pcm, entry: entry.index, tracks: sound.tracks.len(), kind: sound.kind })
}

type Key = (String, usize);

pub enum Slot {
    Loading,
    Ready(Arc<Clip>),
    Failed(Skip),
}

type Inbox = Arc<Mutex<Vec<(Key, Result<Clip, Skip>)>>>;

/// Clips by (`.scd` path, sound number): requested on first use, decoded off the main thread.
pub struct Cache {
    slots: HashMap<Key, (Slot, u64)>,
    inbox: Inbox,
    bytes: usize,
    clock: u64,
    #[cfg(not(target_arch = "wasm32"))]
    tx: std::sync::mpsc::Sender<Key>,
}

impl Cache {
    /// `dir` = the audio pack folder; the files are `<dir>/game/<path>`.
    pub fn new(dir: String) -> Cache {
        let inbox: Inbox = Default::default();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = std::sync::mpsc::channel::<Key>();
            let out = inbox.clone();
            std::thread::Builder::new()
                .name("xivsim-audio-decode".into())
                .spawn(move || {
                    while let Ok(key) = rx.recv() {
                        let r = match xivsim_pack::xpk::read_file(&format!("{dir}/game/{}", key.0)) {
                            Ok(b) => decode_sound(&b, key.1),
                            Err(e) => Err(Skip::Missing(e.to_string())),
                        };
                        out.lock().unwrap().push((key, r));
                    }
                })
                .expect("audio decode thread");
            Cache { slots: HashMap::new(), inbox, bytes: 0, clock: 0, tx }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = dir;
            Cache { slots: HashMap::new(), inbox, bytes: 0, clock: 0 }
        }
    }

    /// Takes what the worker finished, then evicts down to the budget.
    pub fn pump(&mut self) {
        self.clock += 1;
        let done = std::mem::take(&mut *self.inbox.lock().unwrap());
        for (key, r) in done {
            let clock = self.clock;
            match r {
                Ok(c) => {
                    self.bytes += c.pcm.len() * 2;
                    self.slots.insert(key, (Slot::Ready(Arc::new(c)), clock));
                }
                Err(e) => {
                    self.slots.insert(key, (Slot::Failed(e), clock));
                }
            }
        }
        while self.bytes > CACHE_BYTES {
            let oldest = self.slots.iter().filter(|(_, (s, _))| matches!(s, Slot::Ready(_))).min_by_key(|(_, (_, t))| *t).map(|(k, _)| k.clone());
            let Some(k) = oldest else { break };
            if let Some((Slot::Ready(c), _)) = self.slots.remove(&k) {
                self.bytes -= c.pcm.len() * 2;
            }
        }
    }

    /// The slot of a sound, asking for it when it was never asked for.
    pub fn get(&mut self, scd: &str, sound: usize) -> &Slot {
        let key = (scd.to_string(), sound);
        let clock = self.clock;
        if !self.slots.contains_key(&key) {
            self.slots.insert(key.clone(), (Slot::Loading, clock));
            #[cfg(not(target_arch = "wasm32"))]
            let _ = self.tx.send(key.clone());
            #[cfg(target_arch = "wasm32")]
            self.slots.insert(key.clone(), (Slot::Failed(Skip::Missing("no audio source on the web yet".into())), clock));
        }
        let e = self.slots.get_mut(&key).expect("just inserted");
        e.1 = clock;
        &e.0
    }

    /// Bytes of PCM held.
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

/// The index of the audio pack, by path, and the cache of its clips.
pub struct Bank {
    pub tmb: HashMap<String, Vec<C063Ref>>,
    pub avfx: HashMap<String, Vec<EmitterSound>>,
    pub present: BTreeSet<String>,
    pub cache: Cache,
}

impl Bank {
    /// `dir` = the folder of the loaded audio pack.
    pub fn new(pack: &AudioPack, dir: String) -> Bank {
        Bank {
            tmb: pack.index.tmb.iter().map(|t| (t.path.clone(), t.c063.clone())).collect(),
            avfx: pack.index.avfx.iter().map(|a| (a.path.clone(), a.emitter.clone())).collect(),
            present: pack.present.clone(),
            cache: Cache::new(dir),
        }
    }

    pub fn has_file(&self, scd: &str) -> bool {
        self.present.contains(&scd.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-sound, one-entry `.scd` (the layout of `xivformats::scd`'s own tests): a mono MS-ADPCM entry of `blocks` blocks of
    /// 128 samples, whose first block starts at a sample of 100 and then follows the nibbles.
    fn scd_adpcm(blocks: usize, kind: u8, tracks: &[&[u8]]) -> Vec<u8> {
        let mut d = b"SEDBSSCF".to_vec();
        d.extend(3u32.to_le_bytes());
        d.extend([0, 4]);
        d.extend(0x30u16.to_le_bytes());
        d.extend(0u32.to_le_bytes());
        d.resize(0x30, 0);
        d.extend(1u16.to_le_bytes()); // sounds
        d.extend((tracks.len() as u16).to_le_bytes());
        d.extend(1u16.to_le_bytes()); // entries
        d.extend(0u16.to_le_bytes());
        let sound_table_at = 0x30 + 0x20;
        let table_at = sound_table_at + 4;
        for i in 0..6 {
            d.extend(if i == 1 { table_at as u32 } else { 0 }.to_le_bytes());
        }
        let mut rec = vec![0u8; 0x20];
        rec[0] = tracks.len() as u8;
        rec[3] = kind;
        rec[5] = 0x20;
        for t in tracks {
            rec.extend(*t);
        }
        let sat = table_at + 4;
        d.extend((sat as u32).to_le_bytes());
        let entry_at = sat + rec.len();
        d.extend((entry_at as u32).to_le_bytes());
        d.extend(&rec);
        // the entry
        let mut fmt = vec![];
        fmt.extend(2u16.to_le_bytes());
        fmt.extend(1u16.to_le_bytes());
        fmt.extend(44100u32.to_le_bytes());
        fmt.extend(0u32.to_le_bytes());
        fmt.extend(70u16.to_le_bytes());
        fmt.extend(4u16.to_le_bytes());
        fmt.extend(32u16.to_le_bytes());
        fmt.extend(128u16.to_le_bytes());
        fmt.extend(7u16.to_le_bytes());
        for c in [[256i16, 0], [512, -256], [0, 0], [192, 64], [240, 0], [460, -208], [392, -232]] {
            fmt.extend(c[0].to_le_bytes());
            fmt.extend(c[1].to_le_bytes());
        }
        let mut data = Vec::new();
        for _ in 0..blocks {
            data.push(0u8);
            data.extend(16i16.to_le_bytes());
            data.extend(100i16.to_le_bytes());
            data.extend(40i16.to_le_bytes());
            data.resize(data.len() + 64, 0);
        }
        d.extend((data.len() as u32).to_le_bytes());
        d.extend(1u32.to_le_bytes());
        d.extend(44100u32.to_le_bytes());
        d.extend(12u32.to_le_bytes());
        d.extend(0u32.to_le_bytes());
        d.extend(0u32.to_le_bytes());
        d.extend((fmt.len() as u32).to_le_bytes());
        d.extend(0u16.to_le_bytes());
        d.extend(0x0100u16.to_le_bytes());
        d.extend(&fmt);
        d.extend(&data);
        d
    }

    #[test]
    fn a_sound_renders_its_pcm_with_the_right_length_and_is_not_silent() {
        let d = scd_adpcm(3, 0x01, &[&[0, 0, 0, 0]]);
        let c = decode_sound(&d, 0).unwrap();
        assert_eq!((c.channels, c.rate, c.tracks, c.entry), (1, 44100, 1, 0));
        // 3 blocks of 128 samples
        assert_eq!(c.frames(), 3 * 128);
        assert!((c.seconds() - 384.0 / 44100.0).abs() < 1e-9);
        assert!(c.pcm.iter().any(|&s| s != 0), "silent");
        assert_eq!(c.pcm[1], 100);
    }

    #[test]
    fn only_the_first_track_plays_and_unfit_sounds_are_reported() {
        // two tracks naming the same entry: still one clip
        let d = scd_adpcm(1, 0x01, &[&[0, 0, 0, 0], &[1, 0, 0, 0]]);
        assert_eq!(decode_sound(&d, 0).unwrap().tracks, 2);
        // kind 0x0C: the first pair (8-byte tracks)
        let d = scd_adpcm(1, 0x0C, &[&[0, 0, 0, 0, 33, 0, 2, 0]]);
        let c = decode_sound(&d, 0).unwrap();
        assert_eq!((c.kind, c.frames()), (SoundKind::Type0C, 128));
        assert_eq!(decode_sound(&d, 5).unwrap_err(), Skip::NoSuchSound(5));
        let d = scd_adpcm(1, 0x10, &[]);
        assert_eq!(decode_sound(&d, 0).unwrap_err(), Skip::EmptySound);
        assert!(matches!(decode_sound(b"nope", 0), Err(Skip::Parse(_))));
    }

    /// The real pack (game files, not in git): every sound the index names for the first timelines decodes to a clip whose
    /// length is that of its ADPCM stream, and the pack is not silent. Skipped when the files are not here.
    #[test]
    fn the_real_audio_pack_decodes_when_present() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea-audio");
        let Ok(pack) = xivsim_pack::audio::load_dir(&root) else { return };
        if pack.present.is_empty() {
            return;
        }
        let mut loud = 0;
        let mut n = 0;
        for t in pack.index.tmb.iter().take(40) {
            for c in &t.c063 {
                let Ok(bytes) = std::fs::read(root.join("game").join(&c.scd)) else { continue };
                let scd = ScdFile::parse(&bytes).unwrap();
                let Ok(clip) = decode_sound(&bytes, 0) else { continue };
                let e = &scd.entries[clip.entry];
                assert_eq!(clip.frames(), e.adpcm_sample_count().unwrap(), "{}", c.scd);
                assert!(clip.frames() > 0);
                n += 1;
                if clip.pcm.iter().any(|&s| s.unsigned_abs() > 64) {
                    loud += 1;
                }
            }
        }
        assert!(n > 0 && loud > 0, "{n} clips decoded, {loud} not silent");
    }
}
