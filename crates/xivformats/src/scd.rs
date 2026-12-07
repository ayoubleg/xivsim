//! `.scd` sound files (`sound/vfx/...`, `bgcommon/sound/...`, `music/...`).
//!
//! The layout below was read on real files of the installed game (634 effect sounds referenced by the TMB and AVFX of the
//! TEA and DSR packs, plus 42 ambient / music files; `docs/tech/audio.md` has the census). Every field name says whether
//! it was verified or only observed. Nothing here is copied from another reader: the field offsets come from hex dumps,
//! checked on the whole census by `tests/scd.rs` (ignored tests, files given by `XIVSIM_SCD_DIR`).
//!
//! ```text
//! 0x00  "SEDBSSCF"
//! 0x08  u32 version (3 on every file)
//! 0x0C  u8  0 (endianness flag, little endian on every file), u8 4 (not interpreted)
//! 0x0E  u16 header size (0x30), the SSCF header starts there
//! 0x10  u32 file size (equal to the file length on 90 % of the files; not trusted)
//! hs+0x00 u16 sound count, hs+0x02 u16 track count, hs+0x04 u16 audio entry count, hs+0x06 u16 (not interpreted)
//! hs+0x08 u32 track table, hs+0x0C u32 audio entry table (entry count u32 offsets, verified), hs+0x10 u32 layout table,
//! hs+0x14 u32 0, hs+0x18 u32 (not interpreted), hs+0x1C u32 0
//! hs+0x20 sound table: sound count u32 offsets (the table starts right there, no pointer)
//! (the track and layout tables are not read; `docs/tech/audio-re/scd-0x2003.md` has the proofs)
//! sound record (see [`Sound`]; the fields marked "to check" are exposed raw, not interpreted):
//!   +0x00 u8 track count   +0x03 u8 kind (0x01 normal, 0x0C, 0x10 empty)   +0x05 u8 header size (0 means 0x10)
//!   +0x08 f32 probable volume   +0x0C u32 id field; at +header size, one record per track:
//!   kind 0x01: u16 track, u16 audio entry; kind 0x0C: the same then 4 raw bytes
//! audio entry (0x20 bytes, then `extra_size` bytes, then `stream_size` bytes of audio):
//!   +0x00 u32 stream size   +0x04 u32 channels   +0x08 u32 sample rate   +0x0C u32 codec
//!   +0x10 u32 loop start    +0x14 u32 loop end    +0x18 u32 extra size
//!   +0x1C u16 aux chunk count   +0x1E u16 (0x0100 on every real entry, 0 on empty ones, not interpreted)
//! ```
//!
//! The `extra` area holds the aux chunks (`MARK` ..., 8-byte header whose size counts the header), then the codec header:
//!
//! - codec 12, MS-ADPCM: a 50-byte `WAVEFORMATEX` (format tag 2, block align, 7 coefficient pairs); loop points are in
//!   samples, `loop_end` is the index of the last sample (95060 bytes of 70-byte mono blocks = 173824 samples, loop end
//!   173823);
//! - codec 6, Ogg Vorbis: a 0x20-byte header (`u16` encoding, `u8` key, ...,  `u32 +0x10` seek table size, `u32 +0x14`
//!   Vorbis header size), the seek table, then the three Ogg header pages of the stream, XOR-encrypted for the encoding
//!   0x2002 (key = byte +2). The audio stream (`stream_size` bytes, the following Ogg pages, in clear) completes it.
//!   The encoding 0x2003 (all the music tracks seen) encrypts the Vorbis headers and the stream as one run with
//!   `out[i] = in[i] ^ TABLE[((S & 0x3F) + i) & 0xFF] ^ (S & 0x7F)`, `S` = the stream size alone (the seek table stays in
//!   clear); see [`decrypt_2003`]. Vorbis loop points are byte offsets in the stream: the start is the offset of an Ogg
//!   page, the end is `S` ([`SoundEntry::vorbis_loop`]);
//! - codec `0xFFFFFFFF`: an empty slot (0 channels, no data).

use crate::bytes::{u16_at, u32_at};
use crate::{FormatError, Result};

const F: &str = "SCD";

/// The codec field of a sound entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    /// `0xFFFFFFFF`: empty slot, no audio.
    Empty,
    /// 6: Ogg Vorbis.
    Vorbis,
    /// 12: Microsoft ADPCM.
    MsAdpcm,
    /// Any other value (not met on the files read).
    Other(u32),
}

impl Codec {
    fn from_raw(v: u32) -> Self {
        match v {
            0xFFFF_FFFF => Codec::Empty,
            6 => Codec::Vorbis,
            12 => Codec::MsAdpcm,
            o => Codec::Other(o),
        }
    }
}

/// One aux chunk of an entry (tag `MARK` on every file read; its payload is not interpreted).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuxChunk<'a> {
    pub tag: [u8; 4],
    /// The payload (chunk size minus the 8-byte header).
    pub data: &'a [u8],
}

/// One sound of the file.
#[derive(Clone, Debug)]
pub struct SoundEntry<'a> {
    /// Position in the entry table.
    pub index: usize,
    /// File offset of the entry header.
    pub offset: usize,
    pub channels: u32,
    /// Sample rate as stored (the game stores slightly detuned rates such as 44116).
    pub sample_rate: u32,
    pub codec: Codec,
    /// Loop points as stored: samples for MS-ADPCM, bytes of the stream for Vorbis. Both 0 when there is no loop.
    pub loop_start: u32,
    pub loop_end: u32,
    pub aux_chunks: Vec<AuxChunk<'a>>,
    /// The codec header (the extra area without the aux chunks).
    pub codec_header: &'a [u8],
    /// The audio bytes (`stream_size` of them).
    pub data: &'a [u8],
}

/// The kind byte (+0x03) of a sound record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundKind {
    /// 0x01: tracks of 4 bytes.
    Normal,
    /// 0x0C: tracks of 8 bytes (the 4 extra bytes are exposed raw, their meaning is to be checked).
    Type0C,
    /// 0x10: empty sound, no track.
    Empty,
    /// Any other value (not met on the files read): no track is read.
    Other(u8),
}

/// One track reference of a sound: which track and which audio entry it plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackRef<'a> {
    /// Index in the track table.
    pub track: u16,
    /// Index in [`ScdFile::entries`].
    pub entry: u16,
    /// The 4 bytes after the two indices for the kind 0x0C (the 3rd `u16` looks like a cumulative weight 33 / 66 / 100,
    /// the 4th a small number: not interpreted, to be checked); empty for the kind 0x01.
    pub extra: &'a [u8],
}

/// One sound of the sound table (`SdNo` of an effect emitter is its index).
#[derive(Clone, Debug)]
pub struct Sound<'a> {
    /// Index in the sound table.
    pub index: usize,
    /// File offset of the record.
    pub offset: usize,
    pub kind: SoundKind,
    /// The raw kind byte.
    pub kind_raw: u8,
    /// Bytes +0x01, +0x02 and +0x04 of the record (not interpreted).
    pub bytes_01_02_04: [u8; 3],
    /// Header size of the record in bytes (0x20, or 0x10 for the old layout where the stored byte is 0).
    pub header_size: usize,
    /// The f32 at +0x08, 0.2 to 1.0 on the files read: probably a volume (to be checked).
    pub volume_probable: f32,
    /// The u32 at +0x0C (the sound index on `se_vfx_common`, other values elsewhere: to be checked).
    pub id_field: u32,
    /// The whole record header (`header_size` bytes), for the fields not named here (+0x14 duration in ms, +0x18 flags).
    pub header: &'a [u8],
    /// The (track, audio entry) list.
    pub tracks: Vec<TrackRef<'a>>,
}

/// A parsed `.scd`.
#[derive(Clone, Debug)]
pub struct ScdFile<'a> {
    pub version: u32,
    /// Size stored in the header (not always the file length).
    pub declared_size: u32,
    pub header_size: u16,
    /// hs+0x00: number of sounds.
    pub sound_count: u16,
    /// hs+0x02: number of tracks (not the number of audio entries).
    pub track_count: u16,
    /// hs+0x04: number of audio entries, the length of `entries`.
    pub entry_count: u16,
    /// The sound table, `sound_count` long.
    pub sounds: Vec<Sound<'a>>,
    pub entries: Vec<SoundEntry<'a>>,
}

fn rd16(d: &[u8], o: usize, what: &str) -> Result<u16> {
    u16_at(d, o).ok_or_else(|| FormatError::invalid(F, format!("read past the end ({what} at {o})")))
}
fn rd32(d: &[u8], o: usize, what: &str) -> Result<u32> {
    u32_at(d, o).ok_or_else(|| FormatError::invalid(F, format!("read past the end ({what} at {o})")))
}

impl<'a> ScdFile<'a> {
    pub fn parse(d: &'a [u8]) -> Result<Self> {
        if d.len() < 0x10 || &d[..8] != b"SEDBSSCF" {
            return Err(FormatError::invalid(F, "not a SEDBSSCF file"));
        }
        let version = rd32(d, 8, "version")?;
        if d[0x0C] != 0 {
            return Err(FormatError::unsupported(F, format!("endianness flag {}", d[0x0C])));
        }
        let header_size = rd16(d, 0x0E, "header size")?;
        let declared_size = rd32(d, 0x10, "file size")?;
        let hs = header_size as usize;
        let sound_count = rd16(d, hs, "sound count")?;
        let track_count = rd16(d, hs + 2, "track count")?;
        let entry_count = rd16(d, hs + 4, "entry count")?;
        let table = rd32(d, hs + 0x0C, "entry table offset")? as usize;
        let mut entries = Vec::with_capacity(entry_count as usize);
        for index in 0..entry_count as usize {
            let offset = rd32(d, table + 4 * index, "entry offset")? as usize;
            entries.push(Self::entry(d, index, offset)?);
        }
        let mut sounds = Vec::with_capacity(sound_count as usize);
        for index in 0..sound_count as usize {
            let offset = rd32(d, hs + 0x20 + 4 * index, "sound offset")? as usize;
            sounds.push(Self::sound(d, index, offset)?);
        }
        Ok(Self { version, declared_size, header_size, sound_count, track_count, entry_count, sounds, entries })
    }

    fn sound(d: &'a [u8], index: usize, offset: usize) -> Result<Sound<'a>> {
        let bad = |what: &str| FormatError::invalid(F, format!("sound {index}: {what}"));
        let head = d.get(offset..offset + 0x10).ok_or_else(|| bad("record past the end"))?;
        let track_count = head[0] as usize;
        let kind_raw = head[3];
        let kind = match kind_raw {
            0x01 => SoundKind::Normal,
            0x0C => SoundKind::Type0C,
            0x10 => SoundKind::Empty,
            o => SoundKind::Other(o),
        };
        let header_size = if head[5] == 0 { 0x10 } else { head[5] as usize };
        let header = d.get(offset..offset + header_size).ok_or_else(|| bad("header past the end"))?;
        let stride = match kind {
            SoundKind::Normal => 4,
            SoundKind::Type0C => 8,
            SoundKind::Empty | SoundKind::Other(_) => 0,
        };
        let mut tracks = Vec::new();
        if stride != 0 {
            let at = offset + header_size;
            let body = d.get(at..at + stride * track_count).ok_or_else(|| bad("track list past the end"))?;
            for r in body.chunks(stride) {
                tracks.push(TrackRef { track: u16::from_le_bytes([r[0], r[1]]), entry: u16::from_le_bytes([r[2], r[3]]), extra: &r[4..] });
            }
        }
        Ok(Sound {
            index,
            offset,
            kind,
            kind_raw,
            bytes_01_02_04: [head[1], head[2], head[4]],
            header_size,
            volume_probable: f32::from_le_bytes([head[8], head[9], head[10], head[11]]),
            id_field: u32::from_le_bytes([head[12], head[13], head[14], head[15]]),
            header,
            tracks,
        })
    }

    fn entry(d: &'a [u8], index: usize, offset: usize) -> Result<SoundEntry<'a>> {
        let stream_size = rd32(d, offset, "stream size")? as usize;
        let channels = rd32(d, offset + 4, "channels")?;
        let sample_rate = rd32(d, offset + 8, "sample rate")?;
        let codec = Codec::from_raw(rd32(d, offset + 12, "codec")?);
        let loop_start = rd32(d, offset + 16, "loop start")?;
        let loop_end = rd32(d, offset + 20, "loop end")?;
        let extra_size = rd32(d, offset + 24, "extra size")? as usize;
        let aux_count = rd16(d, offset + 28, "aux count")? as usize;
        if codec == Codec::Empty {
            return Ok(SoundEntry { index, offset, channels, sample_rate, codec, loop_start, loop_end, aux_chunks: vec![], codec_header: &[], data: &[] });
        }
        let extra_at = offset + 0x20;
        let extra = d.get(extra_at..extra_at + extra_size).ok_or_else(|| FormatError::invalid(F, format!("entry {index}: extra area past the end")))?;
        let data_at = extra_at + extra_size;
        let data = d.get(data_at..data_at + stream_size).ok_or_else(|| FormatError::invalid(F, format!("entry {index}: audio past the end")))?;
        let mut aux_chunks = Vec::with_capacity(aux_count);
        let mut p = 0usize;
        for _ in 0..aux_count {
            let head = extra.get(p..p + 8).ok_or_else(|| FormatError::invalid(F, format!("entry {index}: truncated aux chunk")))?;
            let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
            let body = extra.get(p + 8..p + size.max(8)).ok_or_else(|| FormatError::invalid(F, format!("entry {index}: aux chunk size {size}")))?;
            aux_chunks.push(AuxChunk { tag: [head[0], head[1], head[2], head[3]], data: body });
            p += size.max(8);
        }
        Ok(SoundEntry { index, offset, channels, sample_rate, codec, loop_start, loop_end, aux_chunks, codec_header: &extra[p..], data })
    }
}

/// The `WAVEFORMATEX` of a MS-ADPCM entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsAdpcmFormat {
    pub channels: u16,
    pub sample_rate: u32,
    /// Bytes per block (70 for mono, 140 for stereo on the files read).
    pub block_align: u16,
    pub samples_per_block: u16,
    pub coefs: Vec<[i16; 2]>,
}

/// Header facts of a Vorbis entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VorbisInfo {
    /// First `u16` of the codec header: 0x2002 (header XOR with a byte key) or 0x2003 (headers and stream, table XOR).
    pub encoding: u16,
    /// Byte +2 of the codec header: the XOR key for the encoding 0x2002.
    pub key: u8,
    pub seek_table_size: u32,
    pub header_size: u32,
}

/// Loop of a Vorbis entry: byte offsets in the audio stream (not samples).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VorbisLoop {
    /// Offset of an Ogg page start, counted from the first byte of the stream (after the Vorbis headers).
    pub start_byte: u32,
    /// The stream size.
    pub end_byte: u32,
}

/// The 256-byte table of the encoding 0x2003, read in the game executable (`docs/tech/audio-re/scd-0x2003.md` §1.2).
const TABLE_2003: [u8; 256] = [
    0x3A, 0x32, 0x32, 0x32, 0x03, 0x7E, 0x12, 0xF7, 0xB2, 0xE2, 0xA2, 0x67, 0x32, 0x32, 0x22, 0x32,
    0x32, 0x52, 0x16, 0x1B, 0x3C, 0xA1, 0x54, 0x7B, 0x1B, 0x97, 0xA6, 0x93, 0x1A, 0x4B, 0xAA, 0xA6,
    0x7A, 0x7B, 0x1B, 0x97, 0xA6, 0xF7, 0x02, 0xBB, 0xAA, 0xA6, 0xBB, 0xF7, 0x2A, 0x51, 0xBE, 0x03,
    0xF4, 0x2A, 0x51, 0xBE, 0x03, 0xF4, 0x2A, 0x51, 0xBE, 0x12, 0x06, 0x56, 0x27, 0x32, 0x32, 0x36,
    0x32, 0xB2, 0x1A, 0x3B, 0xBC, 0x91, 0xD4, 0x7B, 0x58, 0xFC, 0x0B, 0x55, 0x2A, 0x15, 0xBC, 0x40,
    0x92, 0x0B, 0x5B, 0x7C, 0x0A, 0x95, 0x12, 0x35, 0xB8, 0x63, 0xD2, 0x0B, 0x3B, 0xF0, 0xC7, 0x14,
    0x51, 0x5C, 0x94, 0x86, 0x94, 0x59, 0x5C, 0xFC, 0x1B, 0x17, 0x3A, 0x3F, 0x6B, 0x37, 0x32, 0x32,
    0x30, 0x32, 0x72, 0x7A, 0x13, 0xB7, 0x26, 0x60, 0x7A, 0x13, 0xB7, 0x26, 0x50, 0xBA, 0x13, 0xB4,
    0x2A, 0x50, 0xBA, 0x13, 0xB5, 0x2E, 0x40, 0xFA, 0x13, 0x95, 0xAE, 0x40, 0x38, 0x18, 0x9A, 0x92,
    0xB0, 0x38, 0x00, 0xFA, 0x12, 0xB1, 0x7E, 0x00, 0xDB, 0x96, 0xA1, 0x7C, 0x08, 0xDB, 0x9A, 0x91,
    0xBC, 0x08, 0xD8, 0x1A, 0x86, 0xE2, 0x70, 0x39, 0x1F, 0x86, 0xE0, 0x78, 0x7E, 0x03, 0xE7, 0x64,
    0x51, 0x9C, 0x8F, 0x34, 0x6F, 0x4E, 0x41, 0xFC, 0x0B, 0xD5, 0xAE, 0x41, 0xFC, 0x0B, 0xD5, 0xAE,
    0x41, 0xFC, 0x3B, 0x70, 0x71, 0x64, 0x33, 0x32, 0x12, 0x32, 0x32, 0x36, 0x70, 0x34, 0x2B, 0x56,
    0x22, 0x70, 0x3A, 0x13, 0xB7, 0x26, 0x60, 0xBA, 0x1B, 0x94, 0xAA, 0x40, 0x38, 0x00, 0xFA, 0xB2,
    0xE2, 0xA2, 0x67, 0x32, 0x32, 0x12, 0x32, 0xB2, 0x32, 0x32, 0x32, 0x32, 0x75, 0xA3, 0x26, 0x7B,
    0x83, 0x26, 0xF9, 0x83, 0x2E, 0xFF, 0xE3, 0x16, 0x7D, 0xC0, 0x1E, 0x63, 0x21, 0x07, 0xE3, 0x01,
];

/// Encrypts or decrypts (the operation is its own inverse) a Vorbis 0x2003 run in place: `buf` is the Vorbis headers
/// followed by the audio stream, `stream_size` the size of the stream alone (`u32` at +0 of the entry header, not
/// counting the headers nor the seek table).
/// `out[i] = in[i] ^ TABLE[((S & 0x3F) + i) & 0xFF] ^ (S & 0x7F)`.
pub fn decrypt_2003(buf: &mut [u8], stream_size: u32) {
    let b1 = (stream_size & 0x7F) as u8;
    let b2 = (stream_size & 0x3F) as usize;
    for (i, b) in buf.iter_mut().enumerate() {
        *b ^= TABLE_2003[(b2 + i) & 0xFF] ^ b1;
    }
}

const ADAPT: [i32; 16] = [230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230];

impl<'a> SoundEntry<'a> {
    /// The entry duration in samples for MS-ADPCM entries (`None` for the other codecs).
    pub fn adpcm_sample_count(&self) -> Option<usize> {
        let f = self.adpcm_format().ok()?;
        let block = f.block_align as usize;
        let ch = f.channels as usize;
        let full = self.data.len() / block;
        let rest = self.data.len() % block;
        let tail = if rest > 7 * ch { (rest - 7 * ch) * 2 / ch + 2 } else { 0 };
        Some(full * f.samples_per_block as usize + tail)
    }

    pub fn adpcm_format(&self) -> Result<MsAdpcmFormat> {
        if self.codec != Codec::MsAdpcm {
            return Err(FormatError::unsupported(F, "not a MS-ADPCM entry"));
        }
        let h = self.codec_header;
        if h.len() < 18 + 4 || rd16(h, 0, "format tag")? != 2 {
            return Err(FormatError::invalid(F, "MS-ADPCM header is not a WAVEFORMATEX with tag 2"));
        }
        let samples_per_block = rd16(h, 18, "samples per block")?;
        let ncoef = rd16(h, 20, "coefficient count")? as usize;
        let mut coefs = Vec::with_capacity(ncoef);
        for i in 0..ncoef {
            let a = rd16(h, 22 + 4 * i, "coefficient")? as i16;
            let b = rd16(h, 24 + 4 * i, "coefficient")? as i16;
            coefs.push([a, b]);
        }
        let f = MsAdpcmFormat {
            channels: rd16(h, 2, "channels")?,
            sample_rate: rd32(h, 4, "sample rate")?,
            block_align: rd16(h, 12, "block align")?,
            samples_per_block,
            coefs,
        };
        if f.channels == 0 || f.channels > 2 || (f.block_align as usize) < 7 * f.channels as usize {
            return Err(FormatError::invalid(F, "MS-ADPCM header with an impossible channel count or block size"));
        }
        Ok(f)
    }

    /// Decodes a MS-ADPCM entry to interleaved signed 16-bit samples (standard Microsoft ADPCM; a last partial block is
    /// decoded as far as it goes).
    pub fn decode_adpcm(&self) -> Result<Vec<i16>> {
        let f = self.adpcm_format()?;
        let ch = f.channels as usize;
        let block = f.block_align as usize;
        let mut out = Vec::with_capacity(self.adpcm_sample_count().unwrap_or(0) * ch);
        for b in self.data.chunks(block) {
            if b.len() < 7 * ch {
                break;
            }
            let mut pred = [0usize; 2];
            let mut delta = [0i32; 2];
            let mut s1 = [0i32; 2];
            let mut s2 = [0i32; 2];
            for c in 0..ch {
                pred[c] = b[c] as usize;
                if pred[c] >= f.coefs.len() {
                    return Err(FormatError::invalid(F, format!("MS-ADPCM predictor index {} out of {}", pred[c], f.coefs.len())));
                }
            }
            let i16_at = |o: usize| i16::from_le_bytes([b[o], b[o + 1]]) as i32;
            for c in 0..ch {
                delta[c] = i16_at(ch + 2 * c);
                s1[c] = i16_at(3 * ch + 2 * c);
                s2[c] = i16_at(5 * ch + 2 * c);
            }
            for c in 0..ch {
                out.push(s2[c] as i16);
            }
            for c in 0..ch {
                out.push(s1[c] as i16);
            }
            let mut c = 0usize;
            for &byte in &b[7 * ch..] {
                for nib in [byte >> 4, byte & 15] {
                    let [c1, c2] = f.coefs[pred[c]];
                    let signed = nib as i32 - if nib & 8 != 0 { 16 } else { 0 };
                    let p = (s1[c] * c1 as i32 + s2[c] * c2 as i32) / 256 + signed * delta[c];
                    let p = p.clamp(-32768, 32767);
                    s2[c] = s1[c];
                    s1[c] = p;
                    delta[c] = ((ADAPT[nib as usize] * delta[c]) >> 8).max(16);
                    out.push(p as i16);
                    c = (c + 1) % ch;
                }
            }
        }
        Ok(out)
    }

    /// The loop of a Vorbis entry, as stored: byte offsets in the audio stream (the Ogg pages after the headers). The
    /// start is the offset of an Ogg page (proved on the 5 music files), the end is the stream size. `None` when the
    /// entry is not Vorbis or has no loop (both fields 0). The sample position of the start (pre-roll) is to be checked.
    pub fn vorbis_loop(&self) -> Option<VorbisLoop> {
        (self.codec == Codec::Vorbis && (self.loop_start != 0 || self.loop_end != 0)).then_some(VorbisLoop { start_byte: self.loop_start, end_byte: self.loop_end })
    }

    pub fn vorbis_info(&self) -> Result<VorbisInfo> {
        if self.codec != Codec::Vorbis {
            return Err(FormatError::unsupported(F, "not a Vorbis entry"));
        }
        let h = self.codec_header;
        let info = VorbisInfo { encoding: rd16(h, 0, "encoding")?, key: *h.get(2).ok_or_else(|| FormatError::invalid(F, "short Vorbis header"))?, seek_table_size: rd32(h, 0x10, "seek table size")?, header_size: rd32(h, 0x14, "Vorbis header size")? };
        if 0x20u64 + info.seek_table_size as u64 + info.header_size as u64 != h.len() as u64 {
            return Err(FormatError::invalid(F, "Vorbis header sizes do not add up to the extra area"));
        }
        Ok(info)
    }

    /// The Ogg Vorbis stream (decrypted headers followed by the audio pages), ready for a Vorbis decoder.
    /// Encodings 0x2002 (headers XOR a key byte) and 0x2003 (whole run, see [`decrypt_2003`]) are decoded; any other
    /// encoding returns `Unsupported`.
    pub fn vorbis_ogg(&self) -> Result<Vec<u8>> {
        let info = self.vorbis_info()?;
        let start = 0x20 + info.seek_table_size as usize;
        let mut ogg = Vec::with_capacity(info.header_size as usize + self.data.len());
        match info.encoding {
            0x2002 => {
                ogg.extend(self.codec_header[start..].iter().map(|b| b ^ info.key));
                ogg.extend_from_slice(self.data);
            }
            0x2003 => {
                ogg.extend_from_slice(&self.codec_header[start..]);
                ogg.extend_from_slice(self.data);
                decrypt_2003(&mut ogg, self.data.len() as u32);
            }
            other => return Err(FormatError::unsupported(F, format!("Vorbis encoding {other:#06x}"))),
        }
        if !ogg.starts_with(b"OggS") {
            return Err(FormatError::invalid(F, "decrypted Vorbis header does not start with OggS"));
        }
        Ok(ogg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with the given entries (each: entry header fields + extra + data), built the way the real ones are laid out.
    type Entry = (u32, u32, u32, u32, u32, u32, u16, Vec<u8>, Vec<u8>);

    fn build(entries: &[Entry]) -> Vec<u8> {
        build_with(entries, &[], entries.len() as u16)
    }

    /// Same, with sound records (raw bytes, header then track list) and a track count.
    fn build_with(entries: &[Entry], sounds: &[Vec<u8>], track_count: u16) -> Vec<u8> {
        // (stream_size field is data.len()) tuple: channels, rate, codec, loop_start, loop_end, _unused, aux_count, extra, data
        let mut d = b"SEDBSSCF".to_vec();
        d.extend(3u32.to_le_bytes());
        d.extend([0, 4]);
        d.extend(0x30u16.to_le_bytes());
        d.extend(0u32.to_le_bytes());
        d.resize(0x30, 0);
        d.extend((sounds.len() as u16).to_le_bytes());
        d.extend(track_count.to_le_bytes());
        d.extend((entries.len() as u16).to_le_bytes());
        d.extend(0u16.to_le_bytes());
        // six table offsets (hs+0x08 .. hs+0x20), then the sound table starts at hs+0x20
        let sound_table_at = 0x30 + 0x20;
        let table_at = sound_table_at + 4 * sounds.len();
        for i in 0..6 {
            d.extend(if i == 1 { table_at as u32 } else { 0 }.to_le_bytes());
        }
        assert_eq!(d.len(), sound_table_at);
        let mut sat = table_at + 4 * entries.len();
        for s in sounds {
            d.extend((sat as u32).to_le_bytes());
            sat += s.len();
        }
        assert_eq!(d.len(), table_at);
        let mut at = sat;
        let mut body = Vec::new();
        for e in entries {
            d.extend((at as u32).to_le_bytes());
            let mut ent = Vec::new();
            ent.extend((e.8.len() as u32).to_le_bytes());
            ent.extend(e.0.to_le_bytes());
            ent.extend(e.1.to_le_bytes());
            ent.extend(e.2.to_le_bytes());
            ent.extend(e.3.to_le_bytes());
            ent.extend(e.4.to_le_bytes());
            ent.extend((e.7.len() as u32).to_le_bytes());
            ent.extend(e.6.to_le_bytes());
            ent.extend(0x0100u16.to_le_bytes());
            ent.extend(&e.7);
            ent.extend(&e.8);
            at += ent.len();
            body.extend(ent);
        }
        for s in sounds {
            d.extend(s);
        }
        d.extend(body);
        d
    }

    fn wavefmt(channels: u16, block: u16) -> Vec<u8> {
        let mut h = vec![];
        h.extend(2u16.to_le_bytes());
        h.extend(channels.to_le_bytes());
        h.extend(44100u32.to_le_bytes());
        h.extend(0u32.to_le_bytes());
        h.extend(block.to_le_bytes());
        h.extend(4u16.to_le_bytes());
        h.extend(32u16.to_le_bytes());
        let spb = ((block as usize - 7 * channels as usize) * 2 / channels as usize + 2) as u16;
        h.extend(spb.to_le_bytes());
        h.extend(7u16.to_le_bytes());
        for c in [[256i16, 0], [512, -256], [0, 0], [192, 64], [240, 0], [460, -208], [392, -232]] {
            h.extend(c[0].to_le_bytes());
            h.extend(c[1].to_le_bytes());
        }
        h
    }

    #[test]
    fn rejects_other_files() {
        assert!(ScdFile::parse(b"nope").is_err());
        let mut d = build(&[]);
        d[0x0C] = 1;
        assert!(matches!(ScdFile::parse(&d), Err(FormatError::Unsupported { .. })));
    }

    #[test]
    fn adpcm_mono_block() {
        // One 70-byte mono block: predictor 0, delta 16, sample1 100, sample2 40, then nibbles all 0 (no change but the
        // prediction: s1 * 256 / 256 = s1).
        let mut data = vec![0u8];
        data.extend(16i16.to_le_bytes());
        data.extend(100i16.to_le_bytes());
        data.extend(40i16.to_le_bytes());
        data.resize(70, 0);
        let d = build(&[(1, 44100, 12, 0, 127, 0, 0, wavefmt(1, 70), data)]);
        let f = ScdFile::parse(&d).unwrap();
        assert_eq!(f.version, 3);
        let e = &f.entries[0];
        assert_eq!((e.codec, e.channels, e.sample_rate, e.loop_end), (Codec::MsAdpcm, 1, 44100, 127));
        let fmt = e.adpcm_format().unwrap();
        assert_eq!((fmt.block_align, fmt.samples_per_block, fmt.coefs.len(), fmt.coefs[1]), (70, 128, 7, [512, -256]));
        assert_eq!(e.adpcm_sample_count(), Some(128));
        let pcm = e.decode_adpcm().unwrap();
        assert_eq!(pcm.len(), 128);
        assert_eq!((pcm[0], pcm[1]), (40, 100));
        // coefficient pair (256, 0): the prediction is the previous sample, nibble 0 adds nothing
        assert!(pcm[2..].iter().all(|&s| s == 100));
    }

    #[test]
    fn adpcm_nibble_steps() {
        // Stereo block: both channels predictor 0, delta 16, s1 0, s2 0. Nibbles: ch0 +1 then ch1 -1 (0xF) .
        let mut data = vec![0u8, 0];
        for _ in 0..2 {
            data.extend(16i16.to_le_bytes());
        }
        for _ in 0..4 {
            data.extend(0i16.to_le_bytes());
        }
        data.push(0x1F);
        data.resize(140, 0);
        let d = build(&[(2, 44100, 12, 0, 0, 0, 0, wavefmt(2, 140), data)]);
        let pcm = ScdFile::parse(&d).unwrap().entries[0].decode_adpcm().unwrap();
        assert_eq!(pcm.len(), 128 * 2);
        assert_eq!(&pcm[..4], &[0, 0, 0, 0]);
        assert_eq!(&pcm[4..6], &[16, -16]);
    }

    #[test]
    fn aux_chunks_and_empty_slot() {
        let mut extra = b"MARK".to_vec();
        extra.extend(0x20u32.to_le_bytes());
        extra.extend([7u8; 24]);
        extra.extend(wavefmt(1, 70));
        let d = build(&[(1, 44100, 12, 0, 0, 0, 1, extra, vec![0; 70]), (0, 0, 0xFFFF_FFFF, 0, 0, 0, 0, vec![], vec![])]);
        let f = ScdFile::parse(&d).unwrap();
        assert_eq!(f.entries[0].aux_chunks.len(), 1);
        assert_eq!((&f.entries[0].aux_chunks[0].tag, f.entries[0].aux_chunks[0].data.len()), (b"MARK", 24));
        assert_eq!(f.entries[0].codec_header.len(), 50);
        assert_eq!(f.entries[1].codec, Codec::Empty);
        assert!(f.entries[1].data.is_empty());
    }

    fn vorbis_header(encoding: u16, key: u8, seek: &[u8], head: &[u8]) -> Vec<u8> {
        let mut h = vec![0u8; 0x20];
        h[..2].copy_from_slice(&encoding.to_le_bytes());
        h[2] = key;
        h[0x10..0x14].copy_from_slice(&(seek.len() as u32).to_le_bytes());
        h[0x14..0x18].copy_from_slice(&(head.len() as u32).to_le_bytes());
        h.extend(seek);
        h.extend(head);
        h
    }

    #[test]
    fn vorbis_xor_header() {
        let plain = b"OggS-header-pages";
        let enc: Vec<u8> = plain.iter().map(|b| b ^ 0x5E).collect();
        let d = build(&[(2, 44100, 6, 197, 9, 0, 0, vorbis_header(0x2002, 0x5E, &[1, 2, 3, 4], &enc), b"OggS-audio".to_vec())]);
        let e = &ScdFile::parse(&d).unwrap().entries[0];
        let info = e.vorbis_info().unwrap();
        assert_eq!((info.encoding, info.key, info.seek_table_size, info.header_size), (0x2002, 0x5E, 4, plain.len() as u32));
        assert_eq!(e.vorbis_ogg().unwrap(), b"OggS-header-pagesOggS-audio");
    }

    #[test]
    fn vorbis_2003_round_trip() {
        // Plain run = headers then stream; the seek table stays in clear. S is the stream size alone (here 300 bytes, so
        // S & 0x3F = 44 and S & 0x7F = 44; the run is longer than 256 so the table index wraps).
        let mut plain = b"OggS\0\x02".to_vec();
        plain.extend((0..40u8).map(|i| i.wrapping_mul(7)));
        let head_len = plain.len();
        plain.extend(b"OggS");
        plain.extend((0..296u32).map(|i| (i * 31 % 251) as u8));
        let stream_len = plain.len() - head_len;
        assert_eq!(stream_len, 300);
        let mut enc = plain.clone();
        decrypt_2003(&mut enc, stream_len as u32);
        assert_ne!(enc, plain);
        // the formula, spelled out
        for (i, (&e, &p)) in enc.iter().zip(&plain).enumerate() {
            assert_eq!(e, p ^ TABLE_2003[((300 & 0x3F) + i) & 0xFF] ^ (300 & 0x7F) as u8);
        }
        let seek = [9u8, 8, 7, 6];
        let d = build(&[(2, 44100, 6, 12, 300, 0, 0, vorbis_header(0x2003, 0x00, &seek, &enc[..head_len]), enc[head_len..].to_vec())]);
        let e = &ScdFile::parse(&d).unwrap().entries[0];
        assert_eq!(e.vorbis_info().unwrap().encoding, 0x2003);
        assert_eq!(e.vorbis_ogg().unwrap(), plain);
        assert_eq!(e.vorbis_loop(), Some(VorbisLoop { start_byte: 12, end_byte: 300 }));
        assert!(e.adpcm_format().is_err());
    }

    #[test]
    fn vorbis_other_encoding_is_unsupported() {
        let d = build(&[(2, 44100, 6, 0, 0, 0, 0, vorbis_header(0x2004, 0, &[], b"xxxx"), vec![1, 2, 3])]);
        let e = &ScdFile::parse(&d).unwrap().entries[0];
        assert!(matches!(e.vorbis_ogg(), Err(FormatError::Unsupported { .. })));
        assert_eq!(e.vorbis_loop(), None);
    }

    #[test]
    fn entry_count_is_hs_plus_4_not_the_track_count() {
        // 3 audio entries but only 2 tracks: the reader must follow the entry count (se_vfx_common has 107 tracks, 119 entries).
        let adpcm = || (1, 44100, 12, 0, 0, 0, 0, wavefmt(1, 70), vec![0u8; 70]);
        let d = build_with(&[adpcm(), adpcm(), adpcm()], &[], 2);
        let f = ScdFile::parse(&d).unwrap();
        assert_eq!((f.track_count, f.entry_count, f.entries.len()), (2, 3, 3));
        assert_eq!(f.entries[2].index, 2);
    }

    /// A sound record: kind, header size byte, f32 at +8, u32 at +0xC, then the track list.
    fn sound(kind: u8, hsize: u8, vol: f32, id: u32, tracks: &[&[u8]]) -> Vec<u8> {
        let size = if hsize == 0 { 0x10 } else { hsize as usize };
        let mut s = vec![0u8; size];
        s[0] = tracks.len() as u8;
        s[1] = 0x02;
        s[2] = 0x7D;
        s[3] = kind;
        s[4] = 0x08;
        s[5] = hsize;
        s[8..12].copy_from_slice(&vol.to_le_bytes());
        s[12..16].copy_from_slice(&id.to_le_bytes());
        for t in tracks {
            s.extend(*t);
        }
        s
    }

    #[test]
    fn sound_table() {
        let adpcm = || (1, 44100, 12, 0, 0, 0, 0, wavefmt(1, 70), vec![0u8; 70]);
        let sounds = [
            sound(0x10, 0x20, 0.55, 0, &[]),
            sound(0x01, 0x20, 0.25, 1, &[&[0, 0, 2, 0]]),
            sound(0x01, 0x00, 0.4, 9, &[&[1, 0, 0, 0], &[2, 0, 1, 0]]),
            sound(0x0C, 0x20, 0.7, 3, &[&[0, 0, 1, 0, 33, 0, 2, 0], &[1, 0, 2, 0, 66, 0, 3, 0]]),
        ];
        let d = build_with(&[adpcm(), adpcm(), adpcm()], &sounds, 3);
        let f = ScdFile::parse(&d).unwrap();
        assert_eq!(f.sound_count, 4);
        assert_eq!(f.sounds.len(), 4);
        let s = &f.sounds;
        assert_eq!((s[0].kind, s[0].tracks.len()), (SoundKind::Empty, 0));
        assert_eq!((s[1].kind, s[1].header_size, s[1].volume_probable, s[1].id_field), (SoundKind::Normal, 0x20, 0.25, 1));
        assert_eq!((s[1].tracks[0].track, s[1].tracks[0].entry, s[1].tracks[0].extra.len()), (0, 2, 0));
        // old layout: header size byte 0 means 0x10
        assert_eq!((s[2].header_size, s[2].header.len(), s[2].volume_probable, s[2].id_field), (0x10, 0x10, 0.4, 9));
        assert_eq!(s[2].tracks.iter().map(|t| (t.track, t.entry)).collect::<Vec<_>>(), [(1, 0), (2, 1)]);
        assert_eq!(s[2].bytes_01_02_04, [0x02, 0x7D, 0x08]);
        // kind 0x0C: raw extra bytes, nothing interpreted
        assert_eq!(s[3].kind, SoundKind::Type0C);
        assert_eq!(s[3].tracks[0].extra, &[33, 0, 2, 0]);
        assert_eq!((s[3].tracks[1].track, s[3].tracks[1].entry, s[3].tracks[1].extra), (1, 2, &[66u8, 0, 3, 0][..]));
        // every referenced entry is in bounds
        assert!(s.iter().flat_map(|s| &s.tracks).all(|t| (t.entry as usize) < f.entries.len()));
    }

    #[test]
    fn truncated_sound_is_an_error() {
        // 2 tracks announced, 1 present, the record is the last bytes of the file
        let mut rec = sound(0x01, 0x20, 1.0, 0, &[&[0, 0, 0, 0]]);
        rec[0] = 2;
        let d = build_with(&[], &[rec], 1);
        assert!(ScdFile::parse(&d).is_err());
    }

    #[test]
    fn truncated_entry_is_an_error() {
        let mut d = build(&[(1, 44100, 12, 0, 0, 0, 0, wavefmt(1, 70), vec![0; 70])]);
        d.truncate(d.len() - 10);
        assert!(ScdFile::parse(&d).is_err());
    }
}
