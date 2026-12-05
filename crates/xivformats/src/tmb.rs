//! Action timelines (`.tmb`).
//!
//! Layout as read by the trusted C# reader (`Waju-Sims/tools/XivExport/Vfx/XivFormats/Tmb.cs`, itself ported from
//! VFXEditor (MIT): `TmbFile.cs`, `TmbReader.cs`, `C009.cs`, `C012.cs`, `Tmac.cs`, `Tmtr.cs`):
//!
//! - header: `TMLB`, i32 file size, i32 item count (the count includes `TMDH` and `TMAL`);
//! - then `count` items, each: 4-byte magic, i32 item size (stride to the next item), i16 id (+8), i16 time in frames
//!   (+10), then the item's own fields. Offsets stored in fields are relative to the item start + 8 and usually point
//!   into the string / data area after the items.
//! - `TMDH`: u16 at +12 = the timeline length in frames.
//! - `TMTR` (track): its entry ids, an (offset, count) pair at +12 pointing to i16 ids.
//! - `TMAC` (actor): its track ids, an (offset, count) pair at +20.
//! - `C009` (animation): i32 duration +12, i32 unk +16, offset string +20 (the animation path).
//! - `C012` (VFX): i32 duration +12, i32 unk +16, offset string +20 (the `.avfx` path), bind point 1 (+24 u8 origin,
//!   +25 u8 type, +26 i16 id), bind point 2 (+28 .. +31), (offset, count) f32 triples / quadruples for scale +32,
//!   rotation +40, position +48, RGBA +56 (a count other than 3 / 3 / 3 / 4 keeps the default), i32 visibility +64.
//!
//! Every item keeps its raw bytes; items without a typed reader (`TMAL`, `TMPP`, `TMFC`, `C010`, `C011`, `C063`, ...)
//! are only kept raw. The whole file is kept too (`raw`), since the offsets point outside the items.

use crate::{FormatError, GameSource, Result};

const F: &str = "TMB";

/// `C012` fields.
#[derive(Clone, Debug, PartialEq)]
pub struct VfxEntry {
    pub duration: i32,
    pub unk1: i32,
    pub path: String,
    pub bind_origin1: u8,
    pub bind_type1: u8,
    pub bind_id1: i16,
    pub bind_origin2: u8,
    pub bind_type2: u8,
    pub bind_id2: i16,
    pub scale: [f32; 3],
    pub rotation: [f32; 3],
    pub position: [f32; 3],
    pub rgba: [f32; 4],
    pub visibility: i32,
}

/// Typed content of an item.
#[derive(Clone, Debug, PartialEq)]
pub enum TmbData {
    /// `TMDH`: timeline length in frames.
    Header { length: u16 },
    /// `TMAC`: track ids.
    Actor { tracks: Vec<i16> },
    /// `TMTR`: entry ids.
    Track { entries: Vec<i16> },
    /// `C009`: animation.
    Animation { duration: i32, unk1: i32, path: String },
    /// `C012`: VFX.
    Vfx(VfxEntry),
    /// Any other item: only the raw bytes.
    Raw,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TmbItem {
    pub magic: String,
    /// File offset of the item (its magic).
    pub offset: usize,
    pub size: usize,
    pub id: i16,
    /// Frames.
    pub time: i16,
    pub data: TmbData,
    pub raw: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TmbFile {
    pub declared_size: i32,
    /// Every item in file order, `TMDH` / `TMAL` / `TMPP` included.
    pub items: Vec<TmbItem>,
    /// `TMDH` length in frames (0 when there is no `TMDH`).
    pub length: u16,
    pub raw: Vec<u8>,
}

fn i16_at(d: &[u8], o: usize) -> Result<i16> {
    d.get(o..o + 2).map(|s| i16::from_le_bytes([s[0], s[1]])).ok_or_else(|| FormatError::invalid(F, format!("read past the end at {o}")))
}
fn i32_at(d: &[u8], o: usize) -> Result<i32> {
    d.get(o..o + 4).map(|s| i32::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| FormatError::invalid(F, format!("read past the end at {o}")))
}
fn f32_at(d: &[u8], o: usize) -> Result<f32> {
    i32_at(d, o).map(|v| f32::from_bits(v as u32))
}

/// Target of an offset field: item start + 8 + offset.
fn u8_at(d: &[u8], o: usize) -> Result<u8> {
    d.get(o).copied().ok_or_else(|| FormatError::invalid(F, format!("read past the end at {o}")))
}

fn target(item: usize, off: i32) -> Result<usize> {
    usize::try_from(item as i64 + 8 + off as i64).map_err(|_| FormatError::invalid(F, format!("offset {off} points before the file")))
}

fn offset_string(d: &[u8], item: usize, field: usize) -> Result<String> {
    let off = i32_at(d, field)?;
    if off == 0 {
        return Ok(String::new());
    }
    let start = target(item, off)?;
    let s = d.get(start..).ok_or_else(|| FormatError::invalid(F, format!("string offset {start} past the end")))?;
    let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
    Ok(String::from_utf8_lossy(&s[..end]).into_owned())
}

fn offset_floats<const N: usize>(d: &[u8], item: usize, field: usize, default: [f32; N]) -> Result<[f32; N]> {
    let off = i32_at(d, field)?;
    let count = i32_at(d, field + 4)?;
    if off == 0 || count != N as i32 {
        return Ok(default);
    }
    let start = target(item, off)?;
    let mut out = [0f32; N];
    for (i, v) in out.iter_mut().enumerate() {
        *v = f32_at(d, start + 4 * i)?;
    }
    Ok(out)
}

fn offset_shorts(d: &[u8], item: usize, field: usize) -> Result<Vec<i16>> {
    let off = i32_at(d, field)?;
    let count = i32_at(d, field + 4)?;
    if off == 0 {
        return Ok(Vec::new());
    }
    let start = target(item, off)?;
    (0..count.max(0) as usize).map(|i| i16_at(d, start + 2 * i)).collect()
}

impl TmbFile {
    pub fn parse(d: &[u8]) -> Result<Self> {
        if d.len() < 12 || &d[..4] != b"TMLB" {
            return Err(FormatError::invalid(F, "not a TMLB file"));
        }
        let declared_size = i32_at(d, 4)?;
        let count = i32_at(d, 8)?;
        let mut pos = 12usize;
        let mut items = Vec::new();
        let mut length = 0;
        for i in 0..count.max(0) {
            if pos + 8 > d.len() {
                return Err(FormatError::invalid(F, format!("truncated at item {i}")));
            }
            let magic = String::from_utf8_lossy(&d[pos..pos + 4]).into_owned();
            let size = i32_at(d, pos + 4)?;
            if size < 8 || pos + size as usize > d.len() {
                return Err(FormatError::invalid(F, format!("bad item {magic} size {size} at {pos}")));
            }
            let size = size as usize;
            let mut item = TmbItem { magic, offset: pos, size, id: 0, time: 0, data: TmbData::Raw, raw: d[pos..pos + size].to_vec() };
            if size >= 12 {
                item.id = i16_at(d, pos + 8)?;
                item.time = i16_at(d, pos + 10)?;
            }
            item.data = Self::typed(d, pos, &item.magic, size)?;
            if let TmbData::Header { length: l } = item.data {
                length = l;
            }
            items.push(item);
            pos += size;
        }
        Ok(Self { declared_size, items, length, raw: d.to_vec() })
    }

    fn typed(d: &[u8], p: usize, magic: &str, size: usize) -> Result<TmbData> {
        Ok(match magic {
            "TMDH" if size >= 14 => TmbData::Header { length: u16::from_le_bytes([d[p + 12], d[p + 13]]) },
            "TMTR" => TmbData::Track { entries: offset_shorts(d, p, p + 12)? },
            "TMAC" => TmbData::Actor { tracks: offset_shorts(d, p, p + 20)? },
            "C009" => TmbData::Animation { duration: i32_at(d, p + 12)?, unk1: i32_at(d, p + 16)?, path: offset_string(d, p, p + 20)? },
            "C012" => TmbData::Vfx(VfxEntry {
                duration: i32_at(d, p + 12)?,
                unk1: i32_at(d, p + 16)?,
                path: offset_string(d, p, p + 20)?,
                bind_origin1: u8_at(d, p + 24)?,
                bind_type1: u8_at(d, p + 25)?,
                bind_id1: i16_at(d, p + 26)?,
                bind_origin2: u8_at(d, p + 28)?,
                bind_type2: u8_at(d, p + 29)?,
                bind_id2: i16_at(d, p + 30)?,
                scale: offset_floats(d, p, p + 32, [1.0; 3])?,
                rotation: offset_floats(d, p, p + 40, [0.0; 3])?,
                position: offset_floats(d, p, p + 48, [0.0; 3])?,
                rgba: offset_floats(d, p, p + 56, [1.0; 4])?,
                visibility: i32_at(d, p + 64)?,
            }),
            _ => TmbData::Raw,
        })
    }

    pub fn read(src: &dyn GameSource, game_path: &str) -> Result<Self> {
        Self::parse(&src.read(game_path)?)
    }

    /// Items other than `TMDH`, `TMAL` and `TMPP` (the ones the C# reader lists).
    pub fn entries(&self) -> impl Iterator<Item = &TmbItem> {
        self.items.iter().filter(|i| !matches!(i.magic.as_str(), "TMDH" | "TMAL" | "TMPP"))
    }

    /// The text of XivExport's `tmb-dump` command (`Vfx/VfxTmbCommands.cs`), for comparison with its output.
    pub fn xivexport_dump(&self, game_path: &str) -> String {
        let entries: Vec<_> = self.entries().collect();
        let mut s = format!("# {game_path} ({} items)\n", entries.len());
        for e in entries {
            let head = format!("{} @{} size={} id={} time={}", e.magic, e.offset, e.size, e.id, e.time);
            match &e.data {
                TmbData::Animation { duration, path, .. } => s += &format!("{head} duration={duration} path={path}\n"),
                TmbData::Vfx(v) => {
                    s += &format!(
                        "{head} duration={} path={} bind1=(origin {}, type {}, id {}) bind2=(origin {}, type {}, id {}) scale=[{}] rot=[{}] pos=[{}] rgba=[{}] vis={}\n",
                        v.duration,
                        v.path,
                        v.bind_origin1,
                        v.bind_type1,
                        v.bind_id1,
                        v.bind_origin2,
                        v.bind_type2,
                        v.bind_id2,
                        dotnet_floats(&v.scale),
                        dotnet_floats(&v.rotation),
                        dotnet_floats(&v.position),
                        dotnet_floats(&v.rgba),
                        v.visibility
                    )
                }
                TmbData::Actor { tracks: ids } | TmbData::Track { entries: ids } => {
                    s += &format!("{head} ids=[{}]\n", ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(","))
                }
                _ => s += &format!("{head} ids=[]\n"),
            }
        }
        s
    }
}

/// .NET `ToString("0.###", InvariantCulture)` of each value, comma separated.
fn dotnet_floats(v: &[f32]) -> String {
    v.iter().map(|&x| dotnet_fixed3(x)).collect::<Vec<_>>().join(",")
}

fn dotnet_fixed3(x: f32) -> String {
    let s = format!("{:.3}", x);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_owned() } else { s };
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(magic: &str, size: usize, id: i16, time: i16) -> Vec<u8> {
        let mut v = vec![0u8; size];
        v[..4].copy_from_slice(magic.as_bytes());
        v[4..8].copy_from_slice(&(size as i32).to_le_bytes());
        v[8..10].copy_from_slice(&id.to_le_bytes());
        v[10..12].copy_from_slice(&time.to_le_bytes());
        v
    }

    #[test]
    fn synthetic_timeline() {
        let mut d = b"TMLB".to_vec();
        d.extend(0i32.to_le_bytes());
        d.extend(4i32.to_le_bytes());
        let mut tmdh = item("TMDH", 16, 1, 0);
        tmdh[12..14].copy_from_slice(&90u16.to_le_bytes());
        let tmtr_at = 12 + 16;
        let mut tmtr = item("TMTR", 24, 3, 0);
        let c012_at = tmtr_at + 24;
        let mut c012 = item("C012", 72, 4, 10);
        let c063_at = c012_at + 72;
        let c063 = item("C063", 32, 5, 3);
        let tail = c063_at + 32;
        // tail: ids [4, 5], the path, scale [2, 2, 2]
        tmtr[12..16].copy_from_slice(&((tail - tmtr_at - 8) as i32).to_le_bytes());
        tmtr[16..20].copy_from_slice(&2i32.to_le_bytes());
        let path_at = tail + 4;
        let path = b"vfx/common/eff/x.avfx\0";
        let scale_at = path_at + path.len();
        c012[12..16].copy_from_slice(&30i32.to_le_bytes());
        c012[20..24].copy_from_slice(&((path_at - c012_at - 8) as i32).to_le_bytes());
        c012[24] = 1;
        c012[26..28].copy_from_slice(&(-1i16).to_le_bytes());
        c012[32..36].copy_from_slice(&((scale_at - c012_at - 8) as i32).to_le_bytes());
        c012[36..40].copy_from_slice(&3i32.to_le_bytes());
        c012[56..60].copy_from_slice(&((scale_at - c012_at - 8) as i32).to_le_bytes());
        c012[60..64].copy_from_slice(&3i32.to_le_bytes()); // rgba with 3 values: default kept
        for p in [tmdh, tmtr, c012, c063] {
            d.extend(p);
        }
        d.extend(4i16.to_le_bytes());
        d.extend(5i16.to_le_bytes());
        d.extend(path);
        for _ in 0..3 {
            d.extend(2.0f32.to_le_bytes());
        }
        let t = TmbFile::parse(&d).unwrap();
        assert_eq!(t.length, 90);
        assert_eq!(t.items.len(), 4);
        assert_eq!(t.items[1].data, TmbData::Track { entries: vec![4, 5] });
        let TmbData::Vfx(v) = &t.items[2].data else { panic!() };
        assert_eq!(v.path, "vfx/common/eff/x.avfx");
        assert_eq!(v.scale, [2.0; 3]);
        assert_eq!(v.rgba, [1.0; 4]);
        assert_eq!((v.bind_origin1, v.bind_id1, v.bind_id2), (1, -1, 0));
        assert_eq!(t.items[3].data, TmbData::Raw);
        assert_eq!(t.items[3].raw.len(), 32);
        let dump = t.xivexport_dump("a.tmb");
        assert!(dump.starts_with("# a.tmb (3 items)\nTMTR @28 size=24 id=3 time=0 ids=[4,5]\n"), "{dump}");
        assert!(dump.contains("scale=[2,2,2] rot=[0,0,0] pos=[0,0,0] rgba=[1,1,1,1] vis=0\nC063 @124 size=32 id=5 time=3 ids=[]\n"), "{dump}");
    }

    #[test]
    fn dotnet_format() {
        assert_eq!(dotnet_fixed3(1.0), "1");
        assert_eq!(dotnet_fixed3(0.5), "0.5");
        assert_eq!(dotnet_fixed3(-0.25), "-0.25");
        assert_eq!(dotnet_fixed3(1.23456), "1.235");
        assert_eq!(dotnet_fixed3(-0.0), "-0");
        assert_eq!(dotnet_fixed3(100.0), "100");
    }
}
