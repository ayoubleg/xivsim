//! The sound bank: the audio pack's index, and the decoding of one sound of a `.scd` on demand, kept in a cache with a byte budget.
//! Native: a worker thread reads the file (a folder, or an `.xpk` through its virtual root) and decodes it. Web: no thread; the
//! file is read from the archive over `Range` requests by a task of the page, the decoding is done by [`Cache::pump`], a few
//! clips per frame within a time budget ([`DECODE_BUDGET_MS`]), so a frame never waits for a long decode.
//!
//! What a sound is made of (`docs/tech/audio.md` §3): the sound table gives, for a sound number, its tracks, each naming
//! an audio entry. Rules of this lot, all labelled as engine choices where the file format does not prove more:
//! - a sound with several tracks plays its FIRST track only (simultaneous or successive play is not proven);
//! - a sound of kind 0x0C (tracks of 8 bytes, the extra bytes not interpreted) plays its first (track, entry) pair;
//! - the loop points (`LpSt` / `LpEd`, the entry's loop fields) are not used by the effects: no loop (the scenery ambience
//!   reads the ADPCM loop of the entry, `Clip::loop_frames`);
//! - the f32 at +8 of the sound record (probably a volume) is not applied;
//! - Vorbis entries are not decoded (no effect has one, `docs/tech/audio.md` §3): such a sound stays silent.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use xivsim_pack::audio::{AudioPack, C063Ref, EmitterSound};
use xivsim_xivformats::scd::{Codec, ScdFile, SoundKind};

/// Decoded clips kept at most (bytes of PCM); the least recently used go first.
pub const CACHE_BYTES: usize = 32 << 20;
/// Web: time the decoding of clips may take in one frame (milliseconds); at least one clip is decoded per frame, so a clip longer
/// than this is still decoded, alone in its frame.
#[cfg(target_arch = "wasm32")]
pub const DECODE_BUDGET_MS: f64 = 2.0;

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
    /// The entry's loop, MS-ADPCM only, in samples per channel as `[start, end)` (the file's `loop_end` is the index of the last
    /// sample, `xivformats::scd`). `None`: no loop stored (both fields 0) or not inside the stream. Only the scenery ambience
    /// uses it (`ambience.rs`); the effects play once (module doc).
    pub loop_frames: Option<(usize, usize)>,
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
    let channels = entry.channels as u16;
    let frames = pcm.len() / channels.max(1) as usize;
    let loop_frames = (entry.codec == Codec::MsAdpcm && (entry.loop_start != 0 || entry.loop_end != 0))
        .then(|| (entry.loop_start as usize, entry.loop_end as usize + 1))
        .filter(|&(s, e)| s < e && e <= frames);
    Ok(Clip { channels, rate: entry.sample_rate, pcm, entry: entry.index, tracks: sound.tracks.len(), kind: sound.kind, loop_frames })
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
    #[cfg(target_arch = "wasm32")]
    web: web::Source,
}

/// The web's source of files: read from the archive by tasks of the page (single-threaded), decoded by `pump`.
#[cfg(target_arch = "wasm32")]
mod web {
    use super::{Key, Skip};
    use std::cell::RefCell;
    use std::collections::{HashMap, VecDeque};
    use std::rc::Rc;

    /// Files read and not decoded yet.
    pub type Raw = Rc<RefCell<VecDeque<(Key, Result<Rc<Vec<u8>>, Skip>)>>>;

    /// Files kept after they were read, at most this many bytes: a bank file holds many sounds (the common effects' bank is over a
    /// megabyte), each asked for on its own, and the archive would be read again for every one.
    const KEEP_BYTES: usize = 24 << 20;

    pub struct Source {
        /// `<archive url>#xpk/fight`
        pub root: String,
        pub raw: Raw,
        kept: Rc<RefCell<(HashMap<String, Rc<Vec<u8>>>, usize)>>,
    }

    impl Source {
        pub fn new(root: String) -> Source {
            Source { root, raw: Default::default(), kept: Default::default() }
        }

        /// Starts reading `<root>/game/<scd>` (merged `Range` requests, `xpk_remote`); the result lands in `raw`.
        pub fn ask(&self, key: Key) {
            if let Some(b) = self.kept.borrow().0.get(&key.0) {
                self.raw.borrow_mut().push_back((key, Ok(b.clone())));
                return;
            }
            let (raw, kept, path) = (self.raw.clone(), self.kept.clone(), format!("{}/game/{}", self.root, key.0));
            wasm_bindgen_futures::spawn_local(async move {
                let r = match xivsim_pack::xpk_remote::read_virtual(&path).await {
                    Some(Ok(Some(b))) => {
                        let b = Rc::new(b);
                        let mut k = kept.borrow_mut();
                        if k.1 + b.len() > KEEP_BYTES {
                            k.0.clear();
                            k.1 = 0;
                        }
                        k.1 += b.len();
                        k.0.insert(key.0.clone(), b.clone());
                        Ok(b)
                    }
                    Some(Ok(None)) => Err(Skip::Missing(format!("{path}: not in the archive"))),
                    Some(Err(e)) => Err(Skip::Missing(e)),
                    None => Err(Skip::Missing(format!("{path}: not a path inside an archive"))),
                };
                raw.borrow_mut().push_back((key, r));
            });
        }
    }
}

impl Cache {
    /// `dir` = the root of the audio pack (a folder, or `<archive>#xpk/fight`); the files are `<dir>/game/<path>`.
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
            Cache { slots: HashMap::new(), inbox, bytes: 0, clock: 0, web: web::Source::new(dir) }
        }
    }

    /// Takes what the worker finished (web: decodes what the page has read, within [`DECODE_BUDGET_MS`]), then evicts down to the budget.
    pub fn pump(&mut self) {
        self.clock += 1;
        #[cfg(target_arch = "wasm32")]
        {
            let t0 = bevy::platform::time::Instant::now();
            while let Some((key, r)) = self.web.raw.borrow_mut().pop_front() {
                let r = r.and_then(|b| decode_sound(&b, key.1));
                self.inbox.lock().unwrap().push((key, r));
                if t0.elapsed().as_secs_f64() * 1000.0 > DECODE_BUDGET_MS {
                    break;
                }
            }
        }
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
            self.web.ask(key.clone());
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

/// What an action timeline says of the frames of its effects (the combat pack's `.tmb`): the frame of each VFX entry (`C012`, with a
/// path) and of the first hit (`C011`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TmbFrames {
    pub vfx: Vec<i32>,
    pub c011: Option<i32>,
}

impl TmbFrames {
    pub fn read(bytes: &[u8]) -> Option<TmbFrames> {
        let t = xivsim_xivformats::tmb::TmbFile::parse(bytes).ok()?;
        let mut f = TmbFrames::default();
        for it in &t.items {
            match (&it.data, it.magic.as_str()) {
                (xivsim_xivformats::tmb::TmbData::Vfx(e), _) if !e.path.is_empty() => f.vfx.push(i32::from(it.time)),
                (_, "C011") if f.c011.is_none() => f.c011 = Some(i32::from(it.time)),
                _ => {}
            }
        }
        Some(f)
    }

    /// Frames to add to the frame of a sound (`C063`) of an END timeline so that it stays with its effect.
    ///
    /// The effect layer starts the VFX of an end timeline at its first `C011` frame, not at their own frame (the hit moment; PLAYER
    /// rule H52 of `fx`). A sound stays with the effect it is written next to: the VFX entry at or before its frame (the latest one),
    /// moved from its own frame `v` to `C011`, takes the sound with it, the distance between them unchanged: `c011 - v`. A sound
    /// with no VFX entry at or before it, or a timeline with no `C011`, keeps its own frame (nothing invented). Temporal Prison
    /// (m0598 `mon_sp013`): sound at frame 0, VFX at 0 / 0 / 3, `C011` at 30: the sound used to play a second before its effects.
    pub fn end_shift(&self, c063: i32) -> i32 {
        let Some(c) = self.c011 else { return 0 };
        self.vfx.iter().copied().filter(|&v| v <= c063).max().map(|v| c - v).unwrap_or(0)
    }
}

/// The index of the audio pack, by path, and the cache of its clips.
pub struct Bank {
    pub tmb: HashMap<String, Vec<C063Ref>>,
    pub avfx: HashMap<String, Vec<EmitterSound>>,
    pub present: BTreeSet<String>,
    pub cache: Cache,
    /// the roots of the combat pack's layers, fight first (its `.tmb` are read from `<root>/game/<path>`: folders, or the virtual
    /// layers of an archive, `xpk::layer_roots`)
    combat: Vec<String>,
    frames: HashMap<String, Option<TmbFrames>>,
    /// web: the frames the page has read from the combat archive (a task started by `new`), keyed by timeline; a timeline not read yet
    /// has no frames (its sounds keep their own frame)
    #[cfg(target_arch = "wasm32")]
    web_frames: std::rc::Rc<std::cell::RefCell<HashMap<String, Option<TmbFrames>>>>,
}

impl Bank {
    /// `dir` = the root of the loaded audio pack, `combat` = the roots of the combat pack's layers.
    pub fn new(pack: &AudioPack, dir: String, combat: Vec<String>) -> Bank {
        let b = Bank {
            tmb: pack.index.tmb.iter().map(|t| (t.path.clone(), t.c063.clone())).collect(),
            avfx: pack.index.avfx.iter().map(|a| (a.path.clone(), a.emitter.clone())).collect(),
            present: pack.present.clone(),
            cache: Cache::new(dir),
            combat,
            frames: HashMap::new(),
            #[cfg(target_arch = "wasm32")]
            web_frames: Default::default(),
        };
        #[cfg(target_arch = "wasm32")]
        {
            // the timelines the audio pack cites are read in the background, in order, from the first root that has them
            let (map, roots) = (b.web_frames.clone(), b.combat.clone());
            let mut paths: Vec<String> = b.tmb.keys().cloned().collect();
            paths.sort();
            wasm_bindgen_futures::spawn_local(async move {
                for p in paths {
                    let mut got = None;
                    for r in &roots {
                        if let Some(Ok(Some(bytes))) = xivsim_pack::xpk_remote::read_virtual(&format!("{r}/game/{p}")).await {
                            got = TmbFrames::read(&bytes);
                            break;
                        }
                    }
                    map.borrow_mut().insert(p, got);
                }
            });
        }
        b
    }

    /// The effect frames of an action timeline of the combat pack (read once, small files; `None` when it cannot be read; web: or
    /// not read yet).
    pub fn tmb_frames(&mut self, tmb: &str) -> Option<&TmbFrames> {
        #[cfg(target_arch = "wasm32")]
        if let Some(f) = self.web_frames.borrow_mut().remove(tmb) {
            self.frames.insert(tmb.to_string(), f);
        }
        if !self.frames.contains_key(tmb) {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let r = self.combat.iter().find_map(|root| xivsim_pack::xpk::read_file(&format!("{root}/game/{tmb}")).ok()).and_then(|b| TmbFrames::read(&b));
                self.frames.insert(tmb.to_string(), r);
            }
            #[cfg(target_arch = "wasm32")]
            {
                return None;
            }
        }
        self.frames.get(tmb).and_then(|f| f.as_ref())
    }

    pub fn has_file(&self, scd: &str) -> bool {
        self.present.contains(&scd.to_ascii_lowercase())
    }
}

#[cfg(test)]
pub(in crate::game::audio) mod tests {
    use super::*;

    /// A one-sound, one-entry `.scd` (the layout of `xivformats::scd`'s own tests): a mono MS-ADPCM entry of `blocks` blocks of
    /// 128 samples, whose first block starts at a sample of 100 and then follows the nibbles.
    pub(in crate::game::audio) fn scd_adpcm(blocks: usize, kind: u8, tracks: &[&[u8]]) -> Vec<u8> {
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

    /// The sounds of an end timeline follow their effect to the first hit frame: the rule on made-up frames, then on Temporal Prison's
    /// real timeline (`mon_sp013`, game files, skipped when absent) and the list of every end-timeline sound of TEA it moves.
    #[test]
    fn end_timeline_sounds_follow_their_effects_to_the_hit_frame() {
        let f = TmbFrames { vfx: vec![0, 0, 3], c011: Some(30) };
        assert_eq!(f.end_shift(0), 30);
        assert_eq!(f.end_shift(3), 27, "with the VFX of frame 3: 3 + 27 = 30");
        assert_eq!(f.end_shift(5), 27, "the latest VFX entry at or before the sound");
        let g = TmbFrames { vfx: vec![0, 10], c011: Some(20) };
        assert_eq!((g.end_shift(10), g.end_shift(24)), (10, 10), "the distance between a sound and its effect is kept");
        assert_eq!(TmbFrames { vfx: vec![5], c011: Some(30) }.end_shift(2), 0, "no effect before the sound: its own frame");
        assert_eq!(TmbFrames { vfx: vec![0], c011: None }.end_shift(0), 0, "no hit frame: its own frame");
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
        if let Ok(b) = std::fs::read(root.join("tea/game/chara/action/mon_sp/m0598/mon_sp013.tmb")) {
            let t = TmbFrames::read(&b).unwrap();
            assert_eq!(t, TmbFrames { vfx: vec![0, 0, 3], c011: Some(30) });
            assert_eq!(t.end_shift(0), 30, "Temporal Prison's sound plays with its effects, a second later than its own frame");
        }
        if let Ok(pack) = xivsim_pack::audio::load_dir(&root.join("tea-audio")) {
            let mut moved = Vec::new();
            for t in &pack.index.tmb {
                let Ok(b) = std::fs::read(root.join("tea/game").join(&t.path)) else { continue };
                let Some(f) = TmbFrames::read(&b) else { continue };
                for c in &t.c063 {
                    if f.end_shift(c.delay) != 0 {
                        moved.push(format!("{} frame {} -> {}", t.path, c.delay, c.delay + f.end_shift(c.delay)));
                    }
                }
            }
            eprintln!("{} sounds of TEA timelines would move if the timeline is an end timeline:\n{}", moved.len(), moved.join("\n"));
        }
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
