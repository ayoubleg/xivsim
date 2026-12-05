//! Survey of the game interface files (docs/tech/ui-game-assets.md): not a check of the repo, a report plus PNGs in
//! `captures/ui_game/`. Needs `packs/common/game/` filled by `collect ui`.
//! Run: `cargo test --target-dir target-spl -p xivsim-xivformats --test ui_survey -- --ignored --nocapture`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use xivsim_xivformats::fdt::Fdt;
use xivsim_xivformats::tex::TexFile;
use xivsim_xivformats::uld::{children_of, Node, NodeData, Uld};
use xivsim_xivformats::{DirSource, GameSource};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn src() -> DirSource {
    DirSource::new(repo().join("packs/common/game"))
}
fn out_dir() -> PathBuf {
    let d = repo().join("captures/ui_game");
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct Img {
    w: usize,
    h: usize,
    px: Vec<u8>, // RGBA
}

impl Img {
    fn new(w: usize, h: usize, bg: [u8; 4]) -> Img {
        let mut px = vec![0u8; w * h * 4];
        for p in px.chunks_mut(4) {
            p.copy_from_slice(&bg);
        }
        Img { w, h, px }
    }
    fn save(&self, name: &str) {
        let f = std::fs::File::create(out_dir().join(name)).unwrap();
        let mut e = png::Encoder::new(std::io::BufWriter::new(f), self.w as u32, self.h as u32);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&self.px).unwrap();
    }
    /// Source-over blend of `src` (RGBA) rectangle into self, scaled to (dw, dh) with nearest sampling, tinted by `mul` (0..1).
    #[allow(clippy::too_many_arguments)]
    fn blit(&mut self, tex: &Tex, sx: i32, sy: i32, sw: i32, sh: i32, dx: i32, dy: i32, dw: i32, dh: i32, mul: [f32; 4]) {
        if sw <= 0 || sh <= 0 || dw <= 0 || dh <= 0 {
            return;
        }
        for y in 0..dh {
            for x in 0..dw {
                let (px, py) = (dx + x, dy + y);
                if px < 0 || py < 0 || px >= self.w as i32 || py >= self.h as i32 {
                    continue;
                }
                let tx = sx + x * sw / dw;
                let ty = sy + y * sh / dh;
                if tx < 0 || ty < 0 || tx >= tex.w as i32 || ty >= tex.h as i32 {
                    continue;
                }
                let s = &tex.px[(ty as usize * tex.w + tx as usize) * 4..][..4];
                let a = s[3] as f32 / 255.0 * mul[3];
                let d = &mut self.px[(py as usize * self.w + px as usize) * 4..][..4];
                for c in 0..3 {
                    d[c] = (s[c] as f32 * mul[c] * a + d[c] as f32 * (1.0 - a)).clamp(0.0, 255.0) as u8;
                }
                d[3] = (255.0f32).min(d[3] as f32 + a * 255.0) as u8;
            }
        }
    }
}

struct Tex {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

fn load_tex(s: &DirSource, path: &str) -> Option<Tex> {
    let t = TexFile::load(s, path).ok()?;
    let px = t.decode_rgba8(0).ok()?;
    Some(Tex { w: t.width() as usize, h: t.height() as usize, px })
}

fn ulds(s: &DirSource) -> Vec<String> {
    let dir = s.path_of("ui/uld");
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".uld"))
        .map(|n| format!("ui/uld/{n}"))
        .collect();
    v.sort();
    v
}

#[test]
#[ignore]
fn all_collected_ulds_parse() {
    let s = src();
    let mut bad = 0;
    let (mut nodes, mut kinds) = (0usize, BTreeMap::<u32, usize>::new());
    let list = ulds(&s);
    for p in &list {
        match Uld::load(&s, p) {
            Ok(u) => {
                for n in u.widgets.iter().flat_map(|w| &w.nodes).chain(u.components.iter().flat_map(|c| &c.nodes)) {
                    nodes += 1;
                    *kinds.entry(n.kind.min(1000)).or_default() += 1;
                }
            }
            Err(e) => {
                bad += 1;
                println!("FAIL {p}: {e}");
            }
        }
    }
    println!("{} ulds, {} failures, {} nodes, kinds {:?}", list.len(), bad, nodes, kinds);
    assert_eq!(bad, 0);
    // every node of type >= 1000 names a component of its own file, and every image / nine-grid part exists
    let mut dangling = 0;
    for p in &list {
        let u = Uld::load(&s, p).unwrap();
        for n in u.widgets.iter().flat_map(|w| &w.nodes).chain(u.components.iter().flat_map(|c| &c.nodes)) {
            match &n.data {
                NodeData::Image { part_list, part, .. } | NodeData::NineGrid { part_list, part, .. } if *part_list != 0 && u.part(*part_list, *part).is_none() => {
                    dangling += 1;
                    println!("{p}: node {} cites missing part {part_list}.{part}", n.id);
                }
                _ => {}
            }
            if let Some(c) = n.component_id() {
                if u.component(c).is_none() {
                    dangling += 1;
                    println!("{p}: node {} cites missing component {c}", n.id);
                }
            }
        }
    }
    assert_eq!(dangling, 0);
}

#[test]
#[ignore]
fn explore_node_extras() {
    let s = src();
    let mut seen: BTreeMap<u32, usize> = BTreeMap::new();
    for p in ["ui/uld/partylist.uld", "ui/uld/castbar.uld", "ui/uld/targetinfo.uld", "ui/uld/actionbar.uld", "ui/uld/selectstring.uld", "ui/uld/enemylist.uld"] {
        let u = Uld::load(&s, p).unwrap();
        println!("== {p}: assets {:?}", u.assets.iter().map(|a| (a.id, a.path.as_str())).collect::<Vec<_>>());
        println!("   part lists {:?} components {:?} widgets {:?} timelines {}", u.part_lists.iter().map(|l| (l.id, l.parts.len())).collect::<Vec<_>>(), u.components.iter().map(|c| (c.id, c.kind, c.nodes.len())).collect::<Vec<_>>(), u.widgets.iter().map(|w| (w.id, w.nodes.len())).collect::<Vec<_>>(), u.timeline_count);
        for n in u.widgets.iter().flat_map(|w| &w.nodes).chain(u.components.iter().flat_map(|c| &c.nodes)) {
            let k = n.kind.min(1000);
            if matches!(k, 3 | 4 | 5 | 8 | 1000) && *seen.entry(k).or_default() < 3 {
                *seen.get_mut(&k).unwrap() += 1;
                println!("  kind {} id {} {}x{} extra({}) {:02x?}", n.kind, n.id, n.w, n.h, n.extra.len(), n.extra);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// (a) fonts

fn font_page(s: &DirSource, file: usize) -> Tex {
    load_tex(s, &format!("common/font/font{}.tex", file + 1)).unwrap()
}

/// Draws `text` with `font` into `img` at (x, y) (top-left of the line), in `rgb`, reading the glyph channel `chan_map[channel]`.
fn draw_text(img: &mut Img, s: &DirSource, fdt: &Fdt, text: &str, x: i32, y: i32, rgb: [u8; 3], chan_map: [usize; 4]) -> i32 {
    let mut pages: BTreeMap<usize, Tex> = BTreeMap::new();
    let (placed, width) = fdt.layout(text);
    for p in placed {
        let g = fdt.glyphs[p.glyph];
        let page = pages.entry(g.texture_file()).or_insert_with(|| font_page(s, g.texture_file()));
        let ch = chan_map[g.channel()];
        for gy in 0..g.height as i32 {
            for gx in 0..g.width as i32 {
                let (tx, ty) = (g.x as i32 + gx, g.y as i32 + gy);
                let a = page.px[(ty as usize * page.w + tx as usize) * 4 + ch] as f32 / 255.0;
                let (px, py) = (x + p.x + gx, y + p.y + gy);
                if px < 0 || py < 0 || px >= img.w as i32 || py >= img.h as i32 {
                    continue;
                }
                let d = &mut img.px[(py as usize * img.w + px as usize) * 4..][..4];
                for c in 0..3 {
                    d[c] = (rgb[c] as f32 * a + d[c] as f32 * (1.0 - a)) as u8;
                }
            }
        }
    }
    width
}

#[test]
#[ignore]
fn fonts_channel_census() {
    // Which colour channel of the decoded RGBA holds each glyph page: the glyph 'A' of AXIS_14 summed per channel.
    let s = src();
    let fdt = Fdt::parse(&s.read("common/font/axis_14.fdt").unwrap()).unwrap();
    println!("axis_14: {} glyphs, {} kerning pairs, tex {}x{}, size {}, line {}, ascent {}", fdt.glyphs.len(), fdt.kerning.len(), fdt.texture_width, fdt.texture_height, fdt.size, fdt.line_height, fdt.ascent);
    for c in ['A', 'e', 'W'] {
        let g = fdt.glyph(c).unwrap();
        let page = font_page(&s, g.texture_file());
        let mut sums = [0u64; 4];
        for gy in 0..g.height as usize {
            for gx in 0..g.width as usize {
                for ch in 0..4 {
                    sums[ch] += page.px[((g.y as usize + gy) * page.w + g.x as usize + gx) * 4 + ch] as u64;
                }
            }
        }
        println!("{c}: texture_index {} (file {}, channel {}), sums per RGBA channel {:?}", g.texture_index, g.texture_file(), g.channel(), sums);
    }
}

#[test]
#[ignore]
fn survey_fonts() {
    let s = src();
    let chan = [0usize, 1, 2, 3]; // glyph channel -> decoded RGBA channel: the 4 pages are R, G, B, A of the 4444 texel
    let mut img = Img::new(640, 220, [24, 26, 32, 255]);
    let sentence = "Living Liquid  Cruise Chaser  1234567890";
    let mut y = 6;
    for (name, text) in [("axis_14", sentence), ("axis_18", sentence), ("axis_12", sentence), ("trumpgothic_34", "TEA"), ("jupiter_23", "TEA"), ("miedingermid_18", "TEA 12:34 1234567890")] {
        let fdt = Fdt::parse(&s.read(&format!("common/font/{name}.fdt")).unwrap()).unwrap();
        let w = draw_text(&mut img, &s, &fdt, text, 8, y, [240, 240, 235], chan);
        println!("{name}: width {w}, line {}", fdt.line_height);
        y += fdt.line_height as i32 + 6;
    }
    img.save("fonts.png");
}

#[test]
#[ignore]
fn explore_text_extras() {
    let s = src();
    let mut w1: BTreeMap<u32, usize> = BTreeMap::new();
    let mut w2: BTreeMap<[u8; 4], usize> = BTreeMap::new();
    let mut w3: BTreeMap<u32, usize> = BTreeMap::new();
    let mut w45: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for p in ulds(&s) {
        let u = Uld::load(&s, &p).unwrap();
        for n in u.widgets.iter().flat_map(|w| &w.nodes).chain(u.components.iter().flat_map(|c| &c.nodes)) {
            if n.kind == 3 {
                let e = &n.extra;
                let r = |i: usize| u32::from_le_bytes(e[i..i + 4].try_into().unwrap());
                *w1.entry(r(4)).or_default() += 1;
                *w2.entry(e[8..12].try_into().unwrap()).or_default() += 1;
                *w3.entry(r(12)).or_default() += 1;
                *w45.entry((r(16), r(20))).or_default() += 1;
            }
        }
    }
    println!("w1 {:x?}", w1.iter().take(20).collect::<Vec<_>>());
    println!("w2 {:x?}", w2.iter().take(40).collect::<Vec<_>>());
    println!("w3 {:x?}", w3.iter().take(20).collect::<Vec<_>>());
    println!("w45 {:x?}", w45.iter().take(20).collect::<Vec<_>>());
}

#[test]
#[ignore]
fn explore_ninegrid() {
    let s = src();
    let mut m: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
    for p in ulds(&s) {
        let u = Uld::load(&s, &p).unwrap();
        for n in u.widgets.iter().flat_map(|w| &w.nodes).chain(u.components.iter().flat_map(|c| &c.nodes)) {
            if n.kind == 4 {
                *m.entry(n.extra[8..].to_vec()).or_default() += 1;
            }
        }
    }
    let mut v: Vec<_> = m.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    for (e, c) in v.iter().take(25) {
        println!("ng {c:4} {e:02x?}");
    }
    // one concrete example with its part size
    let u = Uld::load(&s, "ui/uld/partylist.uld").unwrap();
    for n in u.widgets.iter().flat_map(|w| &w.nodes).chain(u.components.iter().flat_map(|c| &c.nodes)).filter(|n| n.kind == 4).take(4) {
        let (pl, pt) = (u32::from_le_bytes(n.extra[0..4].try_into().unwrap()), u32::from_le_bytes(n.extra[4..8].try_into().unwrap()));
        println!("example node {} {}x{} list {pl} part {pt} -> {:?} extra {:02x?}", n.id, n.w, n.h, u.part(pl, pt), &n.extra[8..]);
    }
}

#[test]
#[ignore]
fn explore_font_pages() {
    let s = src();
    let fdt = Fdt::parse(&s.read("common/font/axis_14.fdt").unwrap()).unwrap();
    let mut m: BTreeMap<u16, (usize, char)> = BTreeMap::new();
    for g in &fdt.glyphs {
        let e = m.entry(g.texture_index).or_insert((0, g.character().unwrap_or('?')));
        e.0 += 1;
    }
    println!("pages {:?}", m);
}

#[test]
#[ignore]
fn explore_font_t() {
    let s = src();
    for n in ["axis_14", "trumpgothic_34", "jupiter_23", "miedingermid_18", "meidinger_20"] {
        let fdt = Fdt::parse(&s.read(&format!("common/font/{n}.fdt")).unwrap()).unwrap();
        let g = fdt.glyph('T').unwrap();
        println!("T in {n}: index {} x {} y {} {}x{} tex {}x{}", g.texture_index, g.x, g.y, g.width, g.height, fdt.texture_width, fdt.texture_height);
    }
}

#[test]
#[ignore]
fn explore_tree() {
    let s = src();
    let u = Uld::load(&s, "ui/uld/castbar.uld").unwrap();
    for (name, nodes) in [("component 1001", &u.component(1001).unwrap().nodes), ("widget 1", &u.widgets[0].nodes)] {
        println!("-- {name}");
        for n in nodes.iter() {
            println!("id {:2} parent {:2} next {:2} prev {:2} child {:2} kind {:4} pos {:4},{:4} size {}x{} flags {:#x} data {:?}", n.id, n.parent, n.next_sibling, n.prev_sibling, n.child, n.kind, n.x, n.y, n.w, n.h, n.flags, n.data);
        }
    }
}

#[test]
#[ignore]
fn explore_flags() {
    let s = src();
    let mut m: BTreeMap<(u32, u16), usize> = BTreeMap::new();
    for p in ulds(&s) {
        let u = Uld::load(&s, &p).unwrap();
        for n in u.widgets.iter().flat_map(|w| &w.nodes).chain(u.components.iter().flat_map(|c| &c.nodes)) {
            *m.entry((n.kind.min(1000), n.flags)).or_default() += 1;
        }
    }
    let mut v: Vec<_> = m.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    for ((k, f), c) in v.iter().take(30) {
        println!("fl kind {k:4} flags {f:#06x} count {c}");
    }
}

// ---------------------------------------------------------------------------------------------------------------
// (b) part boards and (c) node assembly

struct Ctx<'a> {
    s: &'a DirSource,
    texs: BTreeMap<String, Option<Tex>>,
    fonts: BTreeMap<String, Fdt>,
}

impl<'a> Ctx<'a> {
    fn new(s: &'a DirSource) -> Self {
        Ctx { s, texs: BTreeMap::new(), fonts: BTreeMap::new() }
    }
    fn tex(&mut self, path: &str) -> Option<&Tex> {
        let s = self.s;
        self.texs.entry(path.to_string()).or_insert_with(|| load_tex(s, path)).as_ref()
    }
    fn font(&mut self, name: &str) -> &Fdt {
        let s = self.s;
        self.fonts.entry(name.to_string()).or_insert_with(|| Fdt::parse(&s.read(&format!("common/font/{name}.fdt")).unwrap()).unwrap())
    }
    fn text(&mut self, img: &mut Img, font: &str, text: &str, x: i32, y: i32, rgb: [u8; 3]) -> i32 {
        let fdt = self.font(font).clone();
        draw_text(img, self.s, &fdt, text, x, y, rgb, [0, 1, 2, 3])
    }
}

fn upscale(img: &Img, k: usize) -> Img {
    let mut o = Img::new(img.w * k, img.h * k, [0, 0, 0, 255]);
    for y in 0..o.h {
        for x in 0..o.w {
            let s = &img.px[((y / k) * img.w + x / k) * 4..][..4];
            o.px[(y * o.w + x) * 4..][..4].copy_from_slice(s);
        }
    }
    o
}

fn checker(img: &mut Img, x0: i32, y0: i32, w: i32, h: i32) {
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x0 + x, y0 + y);
            if px < 0 || py < 0 || px >= img.w as i32 || py >= img.h as i32 {
                continue;
            }
            let v = if ((x / 8) + (y / 8)) % 2 == 0 { 70 } else { 96 };
            img.px[(py as usize * img.w + px as usize) * 4..][..4].copy_from_slice(&[v, v, v + 6, 255]);
        }
    }
}

fn outline(img: &mut Img, x0: i32, y0: i32, w: i32, h: i32, c: [u8; 4]) {
    for i in 0..w {
        for y in [y0 - 1, y0 + h] {
            put(img, x0 + i, y, c);
        }
    }
    for j in -1..=h {
        for x in [x0 - 1, x0 + w] {
            put(img, x, y0 + j, c);
        }
    }
}

fn put(img: &mut Img, x: i32, y: i32, c: [u8; 4]) {
    if x >= 0 && y >= 0 && x < img.w as i32 && y < img.h as i32 {
        img.px[(y as usize * img.w + x as usize) * 4..][..4].copy_from_slice(&c);
    }
}

/// Every rectangle of every parts list of `uld`, cut from its atlas, on a checkerboard; labelled `list/part size`.
fn parts_board(ctx: &mut Ctx, uld: &Uld, width: usize, name: &str) {
    // layout pass
    struct Item {
        x: i32,
        y: i32,
        list: u32,
        idx: usize,
    }
    let (mut items, mut heads) = (Vec::new(), Vec::new());
    let (mut x, mut y, mut row_h) = (8i32, 8i32, 0i32);
    for l in &uld.part_lists {
        if x > 8 {
            x = 8;
            y += row_h + 22;
            row_h = 0;
        }
        heads.push((y, l.id, l.parts.len()));
        y += 18;
        for (i, p) in l.parts.iter().enumerate() {
            let (w, h) = (p.w.max(24) as i32, p.h as i32);
            if x + w > width as i32 - 8 && x > 8 {
                x = 8;
                y += row_h + 22;
                row_h = 0;
            }
            items.push(Item { x, y, list: l.id, idx: i });
            x += w + 10;
            row_h = row_h.max(h);
        }
    }
    let height = (y + row_h + 30) as usize;
    let mut img = Img::new(width, height, [30, 32, 38, 255]);
    for (hy, id, n) in heads {
        ctx.text(&mut img, "axis_14", &format!("parts list {id} ({n} parts)"), 8, hy - 2, [255, 214, 120]);
    }
    for it in &items {
        let p = uld.part(it.list, it.idx as u32).copied().unwrap();
        checker(&mut img, it.x, it.y, p.w as i32, p.h as i32);
        let path = uld.asset(p.asset_id).map(|a| a.path.clone());
        if let Some(path) = path {
            if let Some(t) = ctx.tex(&path) {
                let t = Tex { w: t.w, h: t.h, px: t.px.clone() };
                img.blit(&t, p.u as i32, p.v as i32, p.w as i32, p.h as i32, it.x, it.y, p.w as i32, p.h as i32, [1.0; 4]);
            }
        }
        outline(&mut img, it.x, it.y, p.w as i32, p.h as i32, [200, 70, 70, 255]);
        ctx.text(&mut img, "axis_12", &format!("{}.{} a{} {}x{}", it.list, it.idx, p.asset_id, p.w, p.h), it.x, it.y + p.h as i32 + 3, [200, 205, 215]);
    }
    img.save(name);
    println!("{name}: {}x{}, {} parts, {} lists, assets {:?}", img.w, img.h, items.len(), uld.part_lists.len(), uld.assets.iter().map(|a| a.path.as_str()).collect::<Vec<_>>());
}

#[test]
#[ignore]
fn survey_parts_boards() {
    let s = src();
    let mut ctx = Ctx::new(&s);
    for (p, out) in [("ui/uld/partylist.uld", "parts_partylist.png"), ("ui/uld/castbar.uld", "parts_castbar.png")] {
        let u = Uld::load(&s, p).unwrap();
        parts_board(&mut ctx, &u, 1100, out);
    }
}

/// What the assembly draws instead of what the addon code would fill in.
#[derive(Default)]
struct Fill {
    text: BTreeMap<u32, String>,
    /// node id -> width override (a gauge at 60% = 0.6 * its width)
    width: BTreeMap<u32, i32>,
    /// draw these nodes even if their stored flags say hidden
    show: Vec<u32>,
    show_all_images: bool,
    /// node id -> (parts list, part) replacing the stored one (the addon code picks the gauge colour)
    part: BTreeMap<u32, (u32, u32)>,
    /// node ids not drawn inside components (effects the animations only reveal at times)
    hide_in_components: Vec<u32>,
    /// node ids not drawn at the base level
    hide: Vec<u32>,
    /// component nesting depth the fill applies to (0 = a widget's own nodes, 1 = the nodes of a component drawn on its own)
    base: usize,
}

fn font_name(family: u8, size: u8) -> String {
    let fam = ["axis", "miedingermid", "meidinger", "trumpgothic", "jupiter", "jupiter"][family.min(5) as usize];
    let sz = match (family, size) {
        (3, 19) => 184, // TrumpGothic_184
        (_, s) => s as u32,
    };
    format!("{fam}_{sz}")
}

#[allow(clippy::too_many_arguments)]
fn draw_nodes(ctx: &mut Ctx, img: &mut Img, uld: &Uld, nodes: &[Node], parent: i32, ox: i32, oy: i32, alpha: f32, fill: &Fill, depth: usize) {
    // order: first child, then the next_sibling chain; each is drawn over the previous one [inferred from the cast bar gauge:
    // background, fill, frame]. Top level nodes of a widget / component are those with parent 0.
    // `depth` counts component nesting; the fill (texts, widths, parts, show, hide) only applies at `fill.base`.
    let at_base = depth == fill.base;
    let in_component = !at_base;
    let list: Vec<&Node> = if parent == 0 { nodes.iter().filter(|n| n.parent == 0).collect() } else { children_of(nodes, parent) };
    for n in list {
        let shown = n.visible() || (at_base && fill.show.contains(&n.id)) || (fill.show_all_images && matches!(n.data, NodeData::Image { .. } | NodeData::NineGrid { .. }));
        let hidden = (at_base && fill.hide.contains(&n.id)) || (depth > fill.base && fill.hide_in_components.contains(&n.id));
        if !shown || hidden || n.kind == 8 {
            continue;
        }
        let w = fill.width.get(&n.id).copied().filter(|_| at_base).unwrap_or(n.w as i32);
        let (x, y) = (ox + n.x as i32, oy + n.y as i32);
        let a = alpha * n.alpha as f32 / 255.0;
        let mul = [n.multiply[0] as f32 / 100.0, n.multiply[1] as f32 / 100.0, n.multiply[2] as f32 / 100.0, a];
        match &n.data {
            NodeData::Image { part_list, part, .. } => {
                let (part_list, part) = fill.part.get(&n.id).copied().filter(|_| !in_component).unwrap_or((*part_list, *part));
                if let Some(p) = uld.part(part_list, part).copied() {
                    if let Some(path) = uld.asset(p.asset_id).map(|a| a.path.clone()) {
                        if let Some(t) = ctx.tex(&path) {
                            let t = Tex { w: t.w, h: t.h, px: t.px.clone() };
                            img.blit(&t, p.u as i32, p.v as i32, p.w as i32, p.h as i32, x, y, (w as f32 * n.scale_x) as i32, (n.h as f32 * n.scale_y) as i32, mul);
                        }
                    }
                }
            }
            NodeData::NineGrid { part_list, part, top, bottom, left, right, .. } => {
                let (part_list, part) = fill.part.get(&n.id).copied().filter(|_| !in_component).unwrap_or((*part_list, *part));
                if let Some(p) = uld.part(part_list, part).copied() {
                    if let Some(path) = uld.asset(p.asset_id).map(|a| a.path.clone()) {
                        if let Some(t) = ctx.tex(&path) {
                            let t = Tex { w: t.w, h: t.h, px: t.px.clone() };
                            nine_patch(img, &t, p, (*top as i32, *bottom as i32, *left as i32, *right as i32), (x, y, w, n.h as i32), mul);
                        }
                    }
                }
            }
            NodeData::Text { font, font_size, alignment, .. } => {
                if let Some(text) = fill.text.get(&n.id).filter(|_| at_base).cloned() {
                    let name = font_name(*font, *font_size);
                    if ctx.s.exists(&format!("common/font/{name}.fdt")) {
                        let fdt = ctx.font(&name).clone();
                        let (_, tw) = fdt.layout(&text);
                        let ax = match alignment % 3 {
                            0 => 0,
                            1 => (w - tw) / 2,
                            _ => w - tw,
                        };
                        let ay = match alignment / 3 {
                            0 => 0,
                            1 => (n.h as i32 - fdt.line_height as i32) / 2,
                            _ => n.h as i32 - fdt.line_height as i32,
                        };
                        draw_text(img, ctx.s, &fdt, &text, x + ax.max(0), y + ay.max(0), [235, 235, 230], [0, 1, 2, 3]);
                    }
                }
            }
            NodeData::None => {}
        }
        if n.child > 0 {
            draw_nodes(ctx, img, uld, nodes, n.id as i32, x, y, a, fill, depth);
        }
        if let Some(cid) = n.component_id() {
            if let Some(c) = uld.component(cid) {
                if depth < 6 {
                    draw_nodes(ctx, img, uld, &c.nodes, 0, x, y, a, fill, depth + 1);
                }
            }
        }
    }
}

/// Nine-patch blit: corners at 1:1, edges and centre stretched. `cut` = (top, bottom, left, right) in part pixels.
fn nine_patch(img: &mut Img, t: &Tex, p: xivsim_xivformats::uld::Part, cut: (i32, i32, i32, i32), dst: (i32, i32, i32, i32), mul: [f32; 4]) {
    let (top, bottom, left, right) = cut;
    let (pw, ph) = (p.w as i32, p.h as i32);
    let (dx, dy, dw, dh) = dst;
    let xs = [(0, left, 0, left), (left, pw - right, left, dw - right), (pw - right, pw, dw - right, dw)];
    let ys = [(0, top, 0, top), (top, ph - bottom, top, dh - bottom), (ph - bottom, ph, dh - bottom, dh)];
    for &(sy0, sy1, dy0, dy1) in &ys {
        for &(sx0, sx1, dx0, dx1) in &xs {
            img.blit(t, p.u as i32 + sx0, p.v as i32 + sy0, sx1 - sx0, sy1 - sy0, dx + dx0, dy + dy0, dx1 - dx0, dy1 - dy0, mul);
        }
    }
}

#[test]
#[ignore]
fn survey_castbar_assembly() {
    let s = src();
    let mut ctx = Ctx::new(&s);
    let u = Uld::load(&s, "ui/uld/castbar.uld").unwrap();
    let w = &u.widgets[0];
    let mut fill = Fill::default();
    fill.text.insert(4, "Reality Bender".into());
    fill.text.insert(7, "1.8".into());
    // gauge: nodes 10 (part 0), 11 (nine-grid fill, part 2), 12 (part 5), hidden in the file; shown here at 60%, orange fill
    fill.show = vec![10, 11, 12];
    fill.width.insert(11, 96);
    fill.part.insert(11, (2, 4));
    fill.hide_in_components = vec![3, 4]; // glow effects of the icon frame
    let mut img = Img::new(260, 70, [34, 38, 48, 255]);
    draw_nodes(&mut ctx, &mut img, &u, &w.nodes, 0, 20, 8, 1.0, &fill, 0);
    upscale(&img, 3).save("castbar_assembly.png");
    // the same without forcing the hidden nodes: what the stored flags alone show
    let mut img2 = Img::new(260, 70, [34, 38, 48, 255]);
    draw_nodes(&mut ctx, &mut img2, &u, &w.nodes, 0, 20, 8, 1.0, &Fill { text: fill.text.clone(), ..Default::default() }, 0);
    upscale(&img2, 3).save("castbar_assembly_stored_flags.png");
}

#[test]
#[ignore]
fn explore_partylist_member() {
    let s = src();
    let u = Uld::load(&s, "ui/uld/partylist.uld").unwrap();
    for cid in [1006u32, 1005, 1001] {
        println!("-- component {cid}");
        for n in &u.component(cid).unwrap().nodes {
            println!("id {:2} parent {:2} child {:2} next {:2} kind {:4} pos {:4},{:4} size {}x{} flags {:#x} a{} data {:?}", n.id, n.parent, n.child, n.next_sibling, n.kind, n.x, n.y, n.w, n.h, n.flags, n.alpha, n.data);
        }
    }
}

#[test]
#[ignore]
fn survey_partylist_member_assembly() {
    let s = src();
    let mut ctx = Ctx::new(&s);
    let u = Uld::load(&s, "ui/uld/partylist.uld").unwrap();
    let c = u.component(1006).unwrap();
    let mut fill = Fill::default();
    fill.base = 1;
    fill.text.insert(2, "90".into());
    fill.text.insert(4, "Warrior".into());
    fill.text.insert(16, "1".into());
    fill.text.insert(17, "Aurelia Vance".into());
    // selection glow (20, 21), cast gauge (5, 6), status strips (7), empty icon slots (10, 11), the 2nd gauge (13) and the leader mark (18)
    fill.hide = vec![20, 21, 5, 6, 7, 10, 11, 12, 18];
    // nested gauge component 1005: its stored flags only; its numbers (texts 2, 3) are not filled
    let mut img = Img::new(400, 90, [34, 38, 48, 255]);
    draw_nodes(&mut ctx, &mut img, &u, &c.nodes, 0, 4, 8, 1.0, &fill, 1);
    upscale(&img, 2).save("partylist_member_assembly.png");
}

#[test]
#[ignore]
fn explore_fonts_per_uld() {
    let s = src();
    for p in ["partylist", "targetinfo", "targetinfomaintarget", "targetinfocastbar", "targetinfobuffdebuff", "focustargetinfo", "castbar", "actionbar", "status", "statuscustom", "enemylist", "limitbreak", "parameter", "todolist", "nameplate", "chatlog", "selectstring", "contextmenu", "itemdetail", "actiondetail", "tooltips", "screenframe", "exp"] {
        let Ok(u) = Uld::load(&s, &format!("ui/uld/{p}.uld")) else { println!("fonts {p}: missing"); continue };
        let mut m: BTreeMap<String, usize> = BTreeMap::new();
        for n in u.widgets.iter().flat_map(|w| &w.nodes).chain(u.components.iter().flat_map(|c| &c.nodes)) {
            if let NodeData::Text { font, font_size, .. } = n.data {
                *m.entry(font_name(font, font_size)).or_default() += 1;
            }
        }
        let wid: Vec<_> = u.widgets.iter().map(|w| (w.id, w.x, w.y, w.nodes.len())).collect();
        println!("fonts {p}: {:?} widgets {:?} comps {}", m, wid, u.components.len());
    }
}

#[test]
#[ignore]
fn explore_themes() {
    let s = src();
    for dir in ["ui/uld", "ui/uld/img01", "ui/uld/img02", "ui/uld/img03", "ui/uld/img04", "ui/uld/img05", "ui/uld/img06"] {
        for f in ["windowa_bgnormal_hv", "buttona", "scrollbara"] {
            let p = format!("{dir}/{f}.tex");
            if let Some(t) = load_tex(&s, &p) {
                let n = (t.w * t.h) as f64;
                let (mut r, mut g, mut b, mut a) = (0f64, 0f64, 0f64, 0f64);
                for px in t.px.chunks(4) {
                    let al = px[3] as f64;
                    r += px[0] as f64 * al;
                    g += px[1] as f64 * al;
                    b += px[2] as f64 * al;
                    a += al;
                }
                println!("theme {p}: {}x{} mean rgb (alpha weighted) {:.0} {:.0} {:.0}, mean alpha {:.0}", t.w, t.h, r / a.max(1.0), g / a.max(1.0), b / a.max(1.0), a / n);
            } else {
                println!("theme {p}: absent");
            }
        }
    }
}

#[test]
#[ignore]
fn all_collected_fdts_parse() {
    let s = src();
    let mut n = 0;
    for e in std::fs::read_dir(s.path_of("common/font")).unwrap().filter_map(|e| e.ok()) {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".fdt") {
            continue;
        }
        let f = Fdt::parse(&std::fs::read(e.path()).unwrap()).unwrap_or_else(|err| panic!("{name}: {err}"));
        // every glyph rectangle lies inside its page, and decodes to a character
        for g in &f.glyphs {
            assert!(g.x as u32 + g.width as u32 <= f.texture_width as u32 && g.y as u32 + g.height as u32 <= f.texture_height as u32, "{name}: glyph {:x} outside its page", g.utf8);
            assert!(g.character().is_some(), "{name}: glyph {:x} is not UTF-8", g.utf8);
        }
        println!("{name}: {} glyphs, {} kerning, size {}, line {}, ascent {}", f.glyphs.len(), f.kerning.len(), f.size, f.line_height, f.ascent);
        n += 1;
    }
    println!("{n} fdt files");
}
