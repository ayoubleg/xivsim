//! The generic AVFX chunk tree.
//!
//! Port of `Waju-Sims/tools/XivExport/Vfx/Avfx/AvfxChunk.cs` (itself from VFXEditor, MIT, 0ceal0t:
//! `VFXEditor/Formats/AvfxFormat/Base/AvfxBase.Utils.cs`, `ReadNested`, `ReadAvfxName`, `CalculatePadding`).
//!
//! A chunk is a 4-byte tag stored byte-reversed, an int32 content size, the content, then padding to 4 bytes. The
//! size counts the content only. A chunk is a container when its content splits exactly into chunks whose tags are 1-4
//! ASCII letters or digits, except for the tags of [`LEAF_TAGS`] whose content is always raw data. This is the same
//! heuristic as the C# reader, so the two trees are identical (checked by `tests/spike_avfx.rs`).
//!
//! Nothing is dropped: every chunk keeps its stored tag bytes, its content (shared with the file buffer), and its
//! padding bytes; [`Chunk::write_to`] rebuilds the file byte for byte.

use crate::bytes::{f32_at, i32_at};
use crate::{FormatError, Result};
use std::sync::Arc;

/// Tags whose content is raw data (records or strings), never a chunk list (AvfxChunk.cs:10-16).
pub const LEAF_TAGS: &[&str] = &[
    "Keys", // curve key records, 16 bytes each
    "VDrw", "VIdx", "VEmt", "VNum", // model vertices, indices, emitter vertices, emitter order
    "Path", // texture path string
    "Name", "SdNm", // binder / emitter name strings
];

/// A chunk tag as stored in the file (4 bytes, reversed). [`Tag::name`] gives the readable name.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Tag(pub [u8; 4]);

impl Tag {
    /// The readable name: the 4 bytes read backwards, NUL bytes dropped (AvfxChunk.cs `ReadTag`).
    pub fn name(&self) -> String {
        self.0.iter().rev().filter(|b| **b != 0).map(|b| *b as char).collect()
    }
    /// The stored bytes of a name of 1-4 ASCII characters: the name right-aligned in 4 bytes (NUL in front), reversed.
    /// `"ACT"` is stored `T C A \0`, `"X"` is stored `X \0 \0 \0`.
    pub fn from_name(name: &str) -> Tag {
        let b = name.as_bytes();
        assert!(!b.is_empty() && b.len() <= 4, "AVFX tag names have 1-4 bytes: {name:?}");
        let mut t = [0u8; 4];
        for (i, c) in b.iter().rev().enumerate() {
            t[i] = *c;
        }
        Tag(t)
    }
    /// Whether the readable name equals `name` (same rule as the C# string comparison).
    pub fn is(&self, name: &str) -> bool {
        let b = name.as_bytes();
        let mut it = self.0.iter().rev().filter(|c| **c != 0);
        for c in b {
            if it.next() != Some(c) {
                return false;
            }
        }
        it.next().is_none()
    }
    fn is_valid(&self) -> bool {
        // AvfxChunk.cs `IsTag`: 1-4 characters, all ASCII letters or digits (NUL bytes are not characters).
        let mut n = 0;
        for b in self.0.iter().filter(|b| **b != 0) {
            if !b.is_ascii_alphanumeric() {
                return false;
            }
            n += 1;
        }
        n >= 1
    }
}

impl std::fmt::Debug for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.name())
    }
}

/// One chunk. Content bytes are shared with the file buffer.
#[derive(Clone)]
pub struct Chunk {
    pub tag: Tag,
    /// File offset of the content (after the 8-byte header).
    pub offset: usize,
    /// Content length (the stored int32 size).
    pub len: usize,
    /// Padding bytes after the content, as stored (0-3 bytes, normally zeros; fewer when the parent ends first).
    pub padding: Vec<u8>,
    /// Sub-chunks, or `None` for a leaf (raw data).
    pub children: Option<Vec<Chunk>>,
    data: Arc<[u8]>,
}

impl std::fmt::Debug for Chunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("Chunk");
        d.field("tag", &self.tag).field("offset", &self.offset).field("len", &self.len);
        match &self.children {
            Some(c) => d.field("children", c),
            None => d.field("raw", &crate::bytes::hex_upper(&self.raw()[..self.len.min(16)])),
        };
        d.finish()
    }
}

impl PartialEq for Chunk {
    fn eq(&self, o: &Self) -> bool {
        self.tag == o.tag
            && self.offset == o.offset
            && self.padding == o.padding
            && self.raw() == o.raw()
            && self.children == o.children
    }
}

/// Padding after a content of `size` bytes (AvfxChunk.cs `Padding`).
pub fn padding(size: usize) -> usize {
    (4 - size % 4) % 4
}

impl Chunk {
    /// Parses a whole `.avfx` file. The file starts with the reversed `AVFX` tag and its size, like any chunk.
    /// Bytes after the root chunk (none in the files seen) are kept in [`AvfxTree::trailing`].
    pub fn parse_file(bytes: &[u8]) -> Result<AvfxTree> {
        let data: Arc<[u8]> = Arc::from(bytes);
        let (mut root, next) = read_chunk(&data, 0, data.len()).ok_or_else(|| FormatError::invalid("AVFX", "bad header"))?;
        if !root.tag.is("AVFX") {
            return Err(FormatError::invalid("AVFX", format!("root tag is {:?}, expected AVFX", root.tag.name())));
        }
        root.children = try_parse_children(&root);
        let trailing = data[next..].to_vec();
        Ok(AvfxTree { root, trailing })
    }

    /// The readable tag name.
    pub fn name(&self) -> String {
        self.tag.name()
    }
    /// Whether this chunk's tag is `name`.
    pub fn is(&self, name: &str) -> bool {
        self.tag.is(name)
    }
    /// The content bytes (for containers too: the serialized children, as in the file).
    pub fn raw(&self) -> &[u8] {
        &self.data[self.offset..self.offset + self.len]
    }
    pub fn is_leaf(&self) -> bool {
        self.children.is_none()
    }
    /// Sub-chunks (empty for a leaf).
    pub fn kids(&self) -> &[Chunk] {
        self.children.as_deref().unwrap_or(&[])
    }

    /// Writes the chunk back (header, content rebuilt from the children when it has any, padding).
    pub fn write_to(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.tag.0);
        out.extend_from_slice(&(self.len as i32).to_le_bytes());
        match &self.children {
            Some(kids) => {
                let start = out.len();
                for k in kids {
                    k.write_to(out);
                }
                debug_assert_eq!(out.len() - start, self.len, "children of {:?} do not fill the content", self.tag);
            }
            None => out.extend_from_slice(self.raw()),
        }
        out.extend_from_slice(&self.padding);
    }
}

/// A parsed `.avfx` file: the root chunk and any bytes after it.
#[derive(Clone, Debug)]
pub struct AvfxTree {
    pub root: Chunk,
    pub trailing: Vec<u8>,
}

impl AvfxTree {
    /// The file bytes rebuilt from the tree (equal to the input for every file parsed so far).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.root.len + 8 + self.trailing.len());
        self.root.write_to(&mut out);
        out.extend_from_slice(&self.trailing);
        out
    }
}

/// Reads one chunk header at `off` (bounded by `end`). Returns the chunk (no children yet) and the offset after its
/// padding (AvfxChunk.cs `ReadChunk`: `next = min(off + 8 + size + padding, end)`).
fn read_chunk(data: &Arc<[u8]>, off: usize, end: usize) -> Option<(Chunk, usize)> {
    if off + 8 > end {
        return None;
    }
    let tag = Tag(data[off..off + 4].try_into().ok()?);
    let size = i32_at(data, off + 4)?;
    if size < 0 || off + 8 + size as usize > end {
        return None;
    }
    let size = size as usize;
    let content_end = off + 8 + size;
    let next = (content_end + padding(size)).min(end);
    let chunk = Chunk {
        tag,
        offset: off + 8,
        len: size,
        padding: data[content_end..next].to_vec(),
        children: None,
        data: data.clone(),
    };
    Some((chunk, next))
}

/// Splits the content into chunks, recursively; `None` when it does not split exactly (a leaf). AvfxChunk.cs `TryParseChildren`.
fn try_parse_children(chunk: &Chunk) -> Option<Vec<Chunk>> {
    if LEAF_TAGS.iter().any(|t| chunk.tag.is(t)) {
        return None;
    }
    let mut list = Vec::new();
    let end = chunk.offset + chunk.len;
    let mut off = chunk.offset;
    while off < end {
        let (mut child, next) = read_chunk(&chunk.data, off, end)?;
        if !child.tag.is_valid() {
            return None;
        }
        child.children = try_parse_children(&child);
        list.push(child);
        off = next;
    }
    Some(list)
}

/// Typed accessors shared by a chunk (its children) and by a group of chunks (an item cut out of a flat list).
/// Missing children give `None`; the callers apply the C# defaults. Port of AvfxChunk.cs `Child/All/Int/Float/Bool/Text`.
pub trait ChunkList {
    fn chunks(&self) -> &[Chunk];

    /// The first child with this tag.
    fn child(&self, tag: &str) -> Option<&Chunk> {
        self.chunks().iter().find(|c| c.tag.is(tag))
    }
    /// Every child with this tag, in file order.
    fn all<'a>(&'a self, tag: &'a str) -> Box<dyn Iterator<Item = &'a Chunk> + 'a> {
        Box::new(self.chunks().iter().filter(move |c| c.tag.is(tag)))
    }
    /// The last child with this tag (the files repeat item lists, only the last counts: AvfxModel.cs:232-234).
    fn last(&self, tag: &str) -> Option<&Chunk> {
        self.chunks().iter().rev().find(|c| c.tag.is(tag))
    }
    /// First 4 content bytes of the first child with this tag as int32 (`None` if absent or shorter than 4 bytes).
    fn int(&self, tag: &str) -> Option<i32> {
        self.child(tag).and_then(|c| if c.len >= 4 { i32_at(c.raw(), 0) } else { None })
    }
    /// Same bytes as float32.
    fn float(&self, tag: &str) -> Option<f32> {
        self.child(tag).and_then(|c| if c.len >= 4 { f32_at(c.raw(), 0) } else { None })
    }
    /// First content byte != 0 (`None` if absent or empty).
    fn flag(&self, tag: &str) -> Option<bool> {
        self.child(tag).and_then(|c| c.raw().first().map(|b| *b != 0))
    }
    /// Content as ASCII text with trailing NUL bytes removed.
    fn text(&self, tag: &str) -> Option<String> {
        self.child(tag).map(|c| ascii_trim_nul(c.raw()))
    }
}

impl ChunkList for Chunk {
    fn chunks(&self) -> &[Chunk] {
        self.kids()
    }
}
impl ChunkList for [Chunk] {
    fn chunks(&self) -> &[Chunk] {
        self
    }
}
impl ChunkList for Vec<Chunk> {
    fn chunks(&self) -> &[Chunk] {
        self
    }
}

/// ASCII decoding of a string chunk, trailing NULs removed (C# `Encoding.ASCII.GetString(raw).TrimEnd('\0')`: bytes
/// above 0x7f become '?').
pub fn ascii_trim_nul(raw: &[u8]) -> String {
    let s: String = raw.iter().map(|b| if *b < 0x80 { *b as char } else { '?' }).collect();
    s.trim_end_matches('\0').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(name: &str, content: &[u8]) -> Vec<u8> {
        let mut v = Tag::from_name(name).0.to_vec();
        v.extend_from_slice(&(content.len() as i32).to_le_bytes());
        v.extend_from_slice(content);
        v.resize(v.len() + padding(content.len()), 0);
        v
    }

    #[test]
    fn tag_names() {
        assert_eq!(Tag(*b"XFVA").name(), "AVFX");
        assert_eq!(Tag::from_name("AVFX").0, *b"XFVA");
        assert_eq!(Tag::from_name("ACT").0, *b"TCA\0");
        assert_eq!(Tag::from_name("X").0, *b"X\0\0\0");
        assert!(Tag::from_name("ACT").is("ACT"));
        assert!(!Tag::from_name("ACT").is("ACTR"));
        assert!(!Tag::from_name("ACTR").is("ACT"));
    }

    #[test]
    fn nested_parse_and_round_trip() {
        let leaf = chunk("Val", &1.5f32.to_le_bytes());
        let name = chunk("Name", &chunk("null", &[])); // a Name leaf whose bytes would parse as a chunk
        let odd = chunk("bEna", &[1]); // 1-byte content, 3 bytes of padding
        let mut inner = leaf.clone();
        inner.extend(odd.clone());
        let life = chunk("Life", &inner);
        let mut body = life.clone();
        body.extend(name);
        let file = chunk("AVFX", &body);
        let tree = Chunk::parse_file(&file).unwrap();
        assert_eq!(tree.to_bytes(), file);
        let root = &tree.root;
        let life = root.child("Life").unwrap();
        assert_eq!(life.float("Val"), Some(1.5));
        assert_eq!(life.flag("bEna"), Some(true));
        assert!(root.child("Name").unwrap().is_leaf());
        // a node read as int gives its first content bytes, as in C#
        assert_eq!(root.int("Life"), i32_at(&leaf, 0));
    }

    #[test]
    fn non_splitting_content_is_a_leaf() {
        let file = chunk("AVFX", &chunk("TLst", &[1, 2, 3, 4, 5, 6, 7, 8, 9]));
        let tree = Chunk::parse_file(&file).unwrap();
        assert!(tree.root.child("TLst").unwrap().is_leaf());
        assert_eq!(tree.to_bytes(), file);
    }

    #[test]
    fn rejects_other_roots() {
        assert!(Chunk::parse_file(&chunk("ABCD", &[])).is_err());
        assert!(Chunk::parse_file(&[1, 2, 3]).is_err());
    }
}
