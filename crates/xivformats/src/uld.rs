//! `.uld` interface layouts (`ui/uld/*.uld`): the texture assets, the "parts lists" (rectangles in those textures),
//! the reusable components and the widgets (the root layouts of an addon), each with its node tree.
//!
//! Layout [proved on `castbar.uld`, `partylist.uld`, `actionbar.uld` and the other collected files: every file of
//! `packs/common/game/ui_index.toml` parses and the section sizes add up to the file size]; all little-endian:
//!
//! ```text
//! uldh   "uldh" ver(4) u32 atkh_offset u32 widget_atkh_offset         (offsets from the file start)
//! atkh   "atkh" ver(4) u32 assets u32 parts u32 components u32 timelines u32 widgets u32 ? u32 ?   (offsets from the atkh;
//!        0 = no such list; the first atkh holds assets/parts/components/timelines, the second one the widgets)
//! ashd   "ashd" ver(4) u32 count u32 0, then count * { u32 id, [u8;44] path, u32 ?, (ver 0101 only) u32 ? }
//! tphd   "tphd" ver(4) u32 count u32 0, then lists { u32 id, u32 part_count, u32 size, part_count * { u32 asset_id, u16 u, v, w, h } }
//! cohd   "cohd" ver(4) u32 count u32 0, then components { u32 id, u8 ignore_input, u8 drag_arrow, u8 drop_flags, u8 type,
//!                      u32 node_count, u16 size, u16 nodes_offset, component data up to nodes_offset, nodes }
//! tlhd   "tlhd" ver(4) u32 count ...    (animations: only counted here, not decoded)
//! wdhd   "wdhd" ver(4) u32 count u32 0, then widgets { u32 id, u32 alignment, i16 x, i16 y, u16 node_count, u16 size, nodes }
//! node   u32 id, i32 parent, i32 next_sibling, i32 prev_sibling, i32 child, u32 type, u16 node_size, i16 tab_index, [u32;4] ?  (44 bytes)
//!        then 44 bytes common: i16 x, i16 y, u16 w, u16 h, f32 rotation, f32 scale_x, f32 scale_y, i16 origin_x, i16 origin_y,
//!        u16 priority, u16 flags, i16 mul_r, mul_g, mul_b, i16 add_r, add_g, add_b, u8 alpha, u8 clip_count, u16 timeline_id,
//!        then the type-specific bytes up to node_size.
//! ```
//!
//! Node types seen in the 73 collected files: 1 = container, 2 = image, 3 = text, 4 = nine-grid, 8 = collision (hit box),
//! 10 (twice, not decoded), 1000 and above = an instance of the component with that id [proved: component ids are 1001.. and
//! every such node type names an existing component of the file].
//! `flags` 0x10 = visible [inferred: both the hidden-by-default and visible nodes of the cast bar differ on this bit].
//! Multiply colours are percentages (100 = unchanged), add colours are additive offsets [inferred: 100,100,100 everywhere
//! by default]. Sibling links: `child` is the first child, `next_sibling` / `prev_sibling` the neighbours; ids are per
//! component / per widget.

use crate::{FormatError, Result};

pub const FLAG_VISIBLE: u16 = 0x10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub id: u32,
    /// Game path of the texture, e.g. `ui/uld/IconA_Frame.tex` (the game picks `_hr1` for the high-resolution variant).
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub asset_id: u32,
    pub u: u16,
    pub v: u16,
    pub w: u16,
    pub h: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartList {
    pub id: u32,
    pub parts: Vec<Part>,
}

/// Type-specific part of a node.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeData {
    /// Container or collision: nothing decoded (`Node::extra` keeps the bytes).
    None,
    Image { part_list: u32, part: u32, flip: u8, wrap: u8 },
    /// `color` / `edge_color` are small integers in most files (1, 2, 3..., 7; some `0xff000000`): not decoded, kept as stored.
    /// `alignment`: 0..8 as `AlignmentType` (TopLeft, Top, TopRight, Left, Center, Right, BottomLeft, Bottom, BottomRight).
    /// `font`: 0 AXIS, 1 MiedingerMid, 2 Meidinger, 3 TrumpGothic, 4 Jupiter, 5 JupiterLarge; `font_size` in points
    /// (the FDT of that family and size: `AXIS_14`, `MiedingerMid_10`, `Jupiter_23`...).
    Text { text_id: u32, color: u32, alignment: u8, font: u8, font_size: u8, edge_color: u32 },
    /// Nine-patch: the part is cut by `top`, `bottom`, `left`, `right` pixels from each of its edges; the borders keep their
    /// size, the centre stretches. `flags` (0 or 0x0101) and `mode` (0 or 2) are not decoded.
    NineGrid { part_list: u32, part: u32, flags: u16, top: i16, bottom: i16, left: i16, right: i16, mode: u16 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: u32,
    pub parent: i32,
    pub next_sibling: i32,
    pub prev_sibling: i32,
    pub child: i32,
    pub kind: u32,
    pub tab_index: i16,
    pub x: i16,
    pub y: i16,
    pub w: u16,
    pub h: u16,
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub origin_x: i16,
    pub origin_y: i16,
    pub priority: u16,
    pub flags: u16,
    pub multiply: [i16; 3],
    pub add: [i16; 3],
    pub alpha: u8,
    pub clip_count: u8,
    pub timeline_id: u16,
    pub data: NodeData,
    /// Bytes after the common block, as stored.
    pub extra: Vec<u8>,
}

impl Node {
    pub fn visible(&self) -> bool {
        self.flags & FLAG_VISIBLE != 0
    }
    /// Component id when this node instantiates a component.
    pub fn component_id(&self) -> Option<u32> {
        (self.kind >= 1000).then_some(self.kind)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    pub id: u32,
    pub ignore_input: bool,
    pub drag_arrow: bool,
    pub drop_flags: u8,
    /// Component kind (button, gauge, window...; the numbering is not decoded).
    pub kind: u8,
    /// Component-specific bytes between the header and the first node.
    pub data: Vec<u8>,
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    pub id: u32,
    pub alignment: u32,
    pub x: i16,
    pub y: i16,
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug, Default)]
pub struct Uld {
    pub assets: Vec<Asset>,
    pub part_lists: Vec<PartList>,
    pub components: Vec<Component>,
    pub widgets: Vec<Widget>,
    pub timeline_count: u32,
}

struct R<'a> {
    d: &'a [u8],
}

impl<'a> R<'a> {
    fn bytes(&self, o: usize, n: usize, what: &str) -> Result<&'a [u8]> {
        o.checked_add(n)
            .and_then(|e| self.d.get(o..e))
            .ok_or_else(|| FormatError::invalid("ULD", format!("file ends inside {what} (offset {o}, need {n}, size {})", self.d.len())))
    }
    fn u32(&self, o: usize, what: &str) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(o, 4, what)?.try_into().unwrap()))
    }
    fn i32(&self, o: usize, what: &str) -> Result<i32> {
        Ok(self.u32(o, what)? as i32)
    }
    fn u16(&self, o: usize, what: &str) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes(o, 2, what)?.try_into().unwrap()))
    }
    fn i16(&self, o: usize, what: &str) -> Result<i16> {
        Ok(self.u16(o, what)? as i16)
    }
    fn f32(&self, o: usize, what: &str) -> Result<f32> {
        Ok(f32::from_bits(self.u32(o, what)?))
    }
    fn tag(&self, o: usize, tag: &[u8; 4], what: &str) -> Result<()> {
        if self.bytes(o, 4, what)? != tag {
            return Err(FormatError::invalid("ULD", format!("expected {} at offset {o} ({what})", String::from_utf8_lossy(tag))));
        }
        Ok(())
    }
}

fn path_at(r: &R, o: usize) -> Result<String> {
    let b = r.bytes(o, 44, "asset path")?;
    let end = b.iter().position(|&x| x == 0).unwrap_or(b.len());
    Ok(String::from_utf8_lossy(&b[..end]).into_owned())
}

/// Reads one node at `o`; returns it and its stored size.
fn read_node(r: &R, o: usize) -> Result<(Node, usize)> {
    let kind = r.u32(o + 20, "node type")?;
    let size = r.u16(o + 24, "node size")? as usize;
    if size < 88 {
        return Err(FormatError::invalid("ULD", format!("node at {o} has size {size} (< 88)")));
    }
    let c = o + 44;
    let extra = r.bytes(o + 88, size - 88, "node data")?.to_vec();
    let eu32 = |i: usize| extra.get(i..i + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).unwrap_or(0);
    let ei16 = |i: usize| extra.get(i..i + 2).map(|b| i16::from_le_bytes(b.try_into().unwrap())).unwrap_or(0);
    let eb = |i: usize| extra.get(i).copied().unwrap_or(0);
    let data = match kind {
        2 => NodeData::Image { part_list: eu32(0), part: eu32(4), flip: eb(8), wrap: eb(9) },
        3 => NodeData::Text { text_id: eu32(0), color: eu32(4), alignment: eb(8), font: eb(10), font_size: eb(11), edge_color: eu32(12) },
        4 => NodeData::NineGrid { part_list: eu32(0), part: eu32(4), flags: ei16(8) as u16, top: ei16(10), bottom: ei16(12), left: ei16(14), right: ei16(16), mode: ei16(18) as u16 },
        _ => NodeData::None,
    };
    let node = Node {
        id: r.u32(o, "node id")?,
        parent: r.i32(o + 4, "node parent")?,
        next_sibling: r.i32(o + 8, "node next")?,
        prev_sibling: r.i32(o + 12, "node prev")?,
        child: r.i32(o + 16, "node child")?,
        kind,
        tab_index: r.i16(o + 26, "node tab")?,
        x: r.i16(c, "node x")?,
        y: r.i16(c + 2, "node y")?,
        w: r.u16(c + 4, "node w")?,
        h: r.u16(c + 6, "node h")?,
        rotation: r.f32(c + 8, "node rotation")?,
        scale_x: r.f32(c + 12, "node scale")?,
        scale_y: r.f32(c + 16, "node scale")?,
        origin_x: r.i16(c + 20, "node origin")?,
        origin_y: r.i16(c + 22, "node origin")?,
        priority: r.u16(c + 24, "node priority")?,
        flags: r.u16(c + 26, "node flags")?,
        multiply: [r.i16(c + 28, "mul")?, r.i16(c + 30, "mul")?, r.i16(c + 32, "mul")?],
        add: [r.i16(c + 34, "add")?, r.i16(c + 36, "add")?, r.i16(c + 38, "add")?],
        alpha: r.bytes(c + 40, 1, "alpha")?[0],
        clip_count: r.bytes(c + 41, 1, "clip")?[0],
        timeline_id: r.u16(c + 42, "timeline")?,
        data,
        extra,
    };
    Ok((node, size))
}

fn read_nodes(r: &R, mut o: usize, count: usize) -> Result<Vec<Node>> {
    let mut v = Vec::with_capacity(count);
    for _ in 0..count {
        let (n, size) = read_node(r, o)?;
        v.push(n);
        o += size;
    }
    Ok(v)
}

impl Uld {
    pub fn parse(d: &[u8]) -> Result<Uld> {
        let r = R { d };
        r.tag(0, b"uldh", "uldh")?;
        let mut uld = Uld::default();
        let atkh = r.u32(8, "atkh offset")? as usize;
        let atkh2 = r.u32(12, "widget atkh offset")? as usize;
        // First atkh: assets, parts, components, timelines.
        r.tag(atkh, b"atkh", "atkh")?;
        let list = |base: usize, field: usize| -> Result<Option<usize>> {
            let rel = r.u32(base + field, "list offset")? as usize;
            Ok((rel != 0).then_some(base + rel))
        };
        if let Some(o) = list(atkh, 8)? {
            r.tag(o, b"ashd", "asset list")?;
            let ver = r.bytes(o + 4, 4, "version")?;
            let stride = if ver == b"0100" { 52 } else { 56 };
            let n = r.u32(o + 8, "asset count")? as usize;
            for i in 0..n {
                let e = o + 16 + i * stride;
                uld.assets.push(Asset { id: r.u32(e, "asset id")?, path: path_at(&r, e + 4)? });
            }
        }
        if let Some(o) = list(atkh, 12)? {
            r.tag(o, b"tphd", "parts list")?;
            let n = r.u32(o + 8, "list count")? as usize;
            let mut e = o + 16;
            for _ in 0..n {
                let id = r.u32(e, "part list id")?;
                let pc = r.u32(e + 4, "part count")? as usize;
                let size = r.u32(e + 8, "part list size")? as usize;
                let mut parts = Vec::with_capacity(pc);
                for i in 0..pc {
                    let p = e + 12 + i * 12;
                    parts.push(Part { asset_id: r.u32(p, "part")?, u: r.u16(p + 4, "part")?, v: r.u16(p + 6, "part")?, w: r.u16(p + 8, "part")?, h: r.u16(p + 10, "part")? });
                }
                uld.part_lists.push(PartList { id, parts });
                e += size;
            }
        }
        if let Some(o) = list(atkh, 16)? {
            r.tag(o, b"cohd", "component list")?;
            let n = r.u32(o + 8, "component count")? as usize;
            let mut e = o + 16;
            for _ in 0..n {
                let id = r.u32(e, "component id")?;
                let b = r.bytes(e + 4, 4, "component flags")?;
                let node_count = r.u32(e + 8, "component node count")? as usize;
                let size = r.u16(e + 12, "component size")? as usize;
                let off = r.u16(e + 14, "component node offset")? as usize;
                if off < 16 || size < off {
                    return Err(FormatError::invalid("ULD", format!("component {id}: size {size} offset {off}")));
                }
                let data = r.bytes(e + 16, off - 16, "component data")?.to_vec();
                let nodes = read_nodes(&r, e + off, node_count)?;
                uld.components.push(Component { id, ignore_input: b[0] != 0, drag_arrow: b[1] != 0, drop_flags: b[2], kind: b[3], data, nodes });
                e += size;
            }
        }
        if let Some(o) = list(atkh, 20)? {
            r.tag(o, b"tlhd", "timeline list")?;
            uld.timeline_count = r.u32(o + 8, "timeline count")?;
        }
        // Second atkh: widgets (some files have none, or keep them in the first one).
        for base in [atkh, atkh2] {
            if base == 0 || (base == atkh2 && atkh2 == atkh) {
                continue;
            }
            r.tag(base, b"atkh", "atkh")?;
            if let Some(o) = list(base, 24)? {
                r.tag(o, b"wdhd", "widget list")?;
                let n = r.u32(o + 8, "widget count")? as usize;
                let mut e = o + 16;
                for _ in 0..n {
                    let id = r.u32(e, "widget id")?;
                    let alignment = r.u32(e + 4, "widget alignment")?;
                    let x = r.i16(e + 8, "widget x")?;
                    let y = r.i16(e + 10, "widget y")?;
                    let node_count = r.u16(e + 12, "widget node count")? as usize;
                    let size = r.u16(e + 14, "widget size")? as usize;
                    let nodes = read_nodes(&r, e + 16, node_count)?;
                    uld.widgets.push(Widget { id, alignment, x, y, nodes });
                    e += size;
                }
            }
        }
        Ok(uld)
    }

    pub fn load(source: &impl crate::GameSource, game_path: &str) -> Result<Uld> {
        Uld::parse(&source.read(game_path)?)
    }

    pub fn asset(&self, id: u32) -> Option<&Asset> {
        self.assets.iter().find(|a| a.id == id)
    }
    pub fn part_list(&self, id: u32) -> Option<&PartList> {
        self.part_lists.iter().find(|l| l.id == id)
    }
    pub fn component(&self, id: u32) -> Option<&Component> {
        self.components.iter().find(|c| c.id == id)
    }
    /// Part `index` of list `list_id` (the node `part` field indexes the list).
    pub fn part(&self, list_id: u32, index: u32) -> Option<&Part> {
        self.part_list(list_id)?.parts.get(index as usize)
    }
}

/// Children of `parent` in drawing order (first child, then `next_sibling` links), within one node list.
pub fn children_of(nodes: &[Node], parent: i32) -> Vec<&Node> {
    let Some(p) = nodes.iter().find(|n| n.id as i32 == parent) else { return Vec::new() };
    let mut out = Vec::new();
    let mut cur = p.child;
    let mut guard = 0;
    while cur > 0 && guard < nodes.len() {
        let Some(n) = nodes.iter().find(|n| n.id as i32 == cur) else { break };
        out.push(n);
        cur = n.next_sibling;
        guard += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, parent: i32, next: i32, child: i32, kind: u32, size: usize, w: u16) -> Vec<u8> {
        let mut b = vec![0u8; size];
        b[0..4].copy_from_slice(&id.to_le_bytes());
        b[4..8].copy_from_slice(&parent.to_le_bytes());
        b[8..12].copy_from_slice(&next.to_le_bytes());
        b[16..20].copy_from_slice(&child.to_le_bytes());
        b[20..24].copy_from_slice(&kind.to_le_bytes());
        b[24..26].copy_from_slice(&(size as u16).to_le_bytes());
        b[44 + 4..44 + 6].copy_from_slice(&w.to_le_bytes());
        b[44 + 26..44 + 28].copy_from_slice(&0x10u16.to_le_bytes());
        b
    }

    #[test]
    fn parses_a_small_synthetic_file() {
        // uldh + atkh(assets, parts) + atkh2(widgets)
        let mut f = Vec::new();
        f.extend_from_slice(b"uldh0100");
        f.extend_from_slice(&0x10u32.to_le_bytes());
        f.extend_from_slice(&0u32.to_le_bytes()); // patched below
        f.extend_from_slice(b"atkh0100");
        let atkh = 0x10;
        for v in [0x24u32, 0x24 + 16 + 56, 0, 0, 0, 0, 0] {
            f.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(f.len(), atkh + 8 + 28);
        // ashd
        f.extend_from_slice(b"ashd0101");
        f.extend_from_slice(&1u32.to_le_bytes());
        f.extend_from_slice(&0u32.to_le_bytes());
        let mut e = vec![0u8; 56];
        e[0..4].copy_from_slice(&7u32.to_le_bytes());
        e[4..4 + 12].copy_from_slice(b"ui/uld/a.tex");
        f.extend_from_slice(&e);
        // tphd (parts offset must be 0x24 + 16 + 56)
        f.extend_from_slice(b"tphd0100");
        f.extend_from_slice(&1u32.to_le_bytes());
        f.extend_from_slice(&0u32.to_le_bytes());
        f.extend_from_slice(&3u32.to_le_bytes());
        f.extend_from_slice(&1u32.to_le_bytes());
        f.extend_from_slice(&24u32.to_le_bytes());
        f.extend_from_slice(&7u32.to_le_bytes());
        for v in [1u16, 2, 30, 40] {
            f.extend_from_slice(&v.to_le_bytes());
        }
        // second atkh with widgets
        let atkh2 = f.len();
        f[12..16].copy_from_slice(&(atkh2 as u32).to_le_bytes());
        f.extend_from_slice(b"atkh0100");
        for v in [0u32, 0, 0, 0, 0x24, 0, 0] {
            f.extend_from_slice(&v.to_le_bytes());
        }
        f.extend_from_slice(b"wdhd0100");
        f.extend_from_slice(&1u32.to_le_bytes());
        f.extend_from_slice(&0u32.to_le_bytes());
        let n1 = node(1, 0, 0, 2, 1, 88, 100);
        let mut n2 = node(2, 1, 0, 0, 2, 100, 20);
        n2[88..92].copy_from_slice(&3u32.to_le_bytes());
        n2[92..96].copy_from_slice(&0u32.to_le_bytes());
        f.extend_from_slice(&5u32.to_le_bytes());
        f.extend_from_slice(&7u32.to_le_bytes());
        f.extend_from_slice(&(-4i16).to_le_bytes());
        f.extend_from_slice(&9i16.to_le_bytes());
        f.extend_from_slice(&2u16.to_le_bytes());
        f.extend_from_slice(&((16 + n1.len() + n2.len()) as u16).to_le_bytes());
        f.extend_from_slice(&n1);
        f.extend_from_slice(&n2);

        let u = Uld::parse(&f).unwrap();
        assert_eq!(u.assets, vec![Asset { id: 7, path: "ui/uld/a.tex".into() }]);
        assert_eq!(u.part(3, 0), Some(&Part { asset_id: 7, u: 1, v: 2, w: 30, h: 40 }));
        let w = &u.widgets[0];
        assert_eq!((w.id, w.alignment, w.x, w.y, w.nodes.len()), (5, 7, -4, 9, 2));
        assert!(w.nodes[0].visible());
        assert_eq!(w.nodes[1].data, NodeData::Image { part_list: 3, part: 0, flip: 0, wrap: 0 });
        assert_eq!(children_of(&w.nodes, 1).len(), 1);
    }

    #[test]
    fn rejects_garbage() {
        assert!(Uld::parse(b"nope").is_err());
        assert!(Uld::parse(&[0u8; 40]).is_err());
    }
}
