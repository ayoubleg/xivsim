//! PMX (MikuMikuDance) reader, written from the public description of the format (PMX 2.0 / 2.1 specification text
//! published by the format's author). Only what fitting needs is read: header, vertices (BDEF1 / BDEF2 / BDEF4 /
//! SDEF / QDEF), faces, texture paths, materials, bones. Morphs, rigid bodies and joints are ignored.
//!
//! PMX space is left-handed, +Y up, model facing -Z. The reader flips Z (and the triangle winding) so that the
//! source model is right-handed like glTF; the fitter then finds the facing from the arm / leg positions.

use crate::math::*;
use crate::model::*;
use std::path::Path;

struct R<'a> {
    b: &'a [u8],
    o: usize,
    utf8: bool,
}

impl R<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let s = self.b.get(self.o..self.o + n).ok_or("PMX: unexpected end of file")?;
        self.o += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        let s = self.take(2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }
    fn i32(&mut self) -> Result<i32, String> {
        let s = self.take(4)?;
        Ok(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn f32(&mut self) -> Result<f32, String> {
        let s = self.take(4)?;
        Ok(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn v3(&mut self) -> Result<[f64; 3], String> {
        Ok([self.f32()? as f64, self.f32()? as f64, self.f32()? as f64])
    }
    /// signed index of `size` bytes (-1 = none)
    fn sidx(&mut self, size: u8) -> Result<i64, String> {
        Ok(match size {
            1 => self.u8()? as i8 as i64,
            2 => self.u16()? as i16 as i64,
            _ => self.i32()? as i64,
        })
    }
    /// unsigned vertex index
    fn uidx(&mut self, size: u8) -> Result<u32, String> {
        Ok(match size {
            1 => self.u8()? as u32,
            2 => self.u16()? as u32,
            _ => self.i32()? as u32,
        })
    }
    fn text(&mut self) -> Result<String, String> {
        let n = self.i32()?;
        if n < 0 {
            return Err("PMX: negative text length".into());
        }
        let utf8 = self.utf8;
        let s = self.take(n as usize)?;
        Ok(if utf8 {
            String::from_utf8_lossy(s).into_owned()
        } else {
            let u: Vec<u16> = s.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&u)
        })
    }
}

pub fn load(path: &Path) -> Result<SrcModel, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.is_empty() {
        return Err(format!("{}: the file is empty (0 bytes): the download or the extraction failed, get the model again", path.display()));
    }
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    from_bytes(&bytes, &dir, path.file_stem().and_then(|s| s.to_str()).unwrap_or("model"))
}

pub fn from_bytes(bytes: &[u8], dir: &Path, name: &str) -> Result<SrcModel, String> {
    let mut r = R { b: bytes, o: 0, utf8: false };
    if bytes.len() < 4 {
        return Err(format!("not a PMX file: only {} bytes (truncated or empty file)", bytes.len()));
    }
    if r.take(4)? != b"PMX " {
        return Err("not a PMX file (PMX 1.0 / PMD are not supported)".into());
    }
    let version = r.f32()?;
    let ng = r.u8()? as usize;
    let g: Vec<u8> = r.take(ng)?.to_vec();
    if g.len() < 8 {
        return Err("PMX: short globals".into());
    }
    r.utf8 = g[0] == 1;
    let (add_uv, vsz, tsz, _msz, bsz) = (g[1] as usize, g[2], g[3], g[4], g[5]);
    let model_name = r.text()?;
    let _en = r.text()?;
    let _c1 = r.text()?;
    let _c2 = r.text()?;
    let mut model = SrcModel { name: name.to_string(), kind: format!("PMX {version:.1}"), ..Default::default() };
    let _ = model_name;

    // vertices
    struct V {
        p: V3,
        n: V3,
        uv: [f64; 2],
        j: [usize; 4],
        w: [f64; 4],
    }
    let nv = r.i32()?.max(0) as usize;
    let mut verts: Vec<V> = Vec::with_capacity(nv);
    for _ in 0..nv {
        let p = r.v3()?;
        let n = r.v3()?;
        let uv = [r.f32()? as f64, r.f32()? as f64];
        for _ in 0..add_uv {
            r.take(16)?;
        }
        let wt = r.u8()?;
        let mut j = [0usize; 4];
        let mut w = [0.0; 4];
        let bi = |x: i64| x.max(0) as usize;
        match wt {
            0 => {
                j[0] = bi(r.sidx(bsz)?);
                w[0] = 1.0;
            }
            1 | 3 => {
                j[0] = bi(r.sidx(bsz)?);
                j[1] = bi(r.sidx(bsz)?);
                let a = r.f32()? as f64;
                w = [a, 1.0 - a, 0.0, 0.0];
                if wt == 3 {
                    r.take(36)?;
                }
            }
            2 | 4 => {
                for jj in &mut j {
                    *jj = bi(r.sidx(bsz)?);
                }
                for ww in &mut w {
                    *ww = r.f32()? as f64;
                }
            }
            t => return Err(format!("PMX: unknown weight type {t}")),
        }
        r.f32()?; // edge scale
        verts.push(V { p: [p[0], p[1], -p[2]], n: [n[0], n[1], -n[2]], uv, j, w });
    }
    // faces
    let ni = r.i32()?.max(0) as usize;
    let mut idx = Vec::with_capacity(ni);
    for _ in 0..ni {
        idx.push(r.uidx(vsz)?);
    }
    // textures
    let nt = r.i32()?.max(0) as usize;
    let mut tex_paths = Vec::new();
    for _ in 0..nt {
        tex_paths.push(r.text()?);
    }
    let mut tex_slot: std::collections::HashMap<i64, usize> = Default::default();
    let mut load_tex = |model: &mut SrcModel, i: i64| -> Option<usize> {
        if i < 0 {
            return None;
        }
        if let Some(&s) = tex_slot.get(&i) {
            return Some(s);
        }
        let rel = tex_paths.get(i as usize)?.replace('\\', "/");
        let p = dir.join(&rel);
        let res = std::fs::read(&p).map_err(|e| format!("texture {rel}: {e}")).and_then(|b| image::load_from_memory(&b).map(|i| i.to_rgba8()).map_err(|e| format!("texture {rel}: {e}")));
        match res {
            Ok(im) => {
                model.images.push(im);
                tex_slot.insert(i, model.images.len() - 1);
                Some(model.images.len() - 1)
            }
            Err(e) => {
                model.warnings.push(e);
                None
            }
        }
    };
    // materials
    let nm = r.i32()?.max(0) as usize;
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    // materials with a diffuse alpha of 0: in MMD they are shown by a material morph only (tears, blush, extra eyes);
    // the sim has no morphs, so they would be invisible faces that still cost a draw
    let mut hidden: Vec<bool> = Vec::new();
    let mut start = 0usize;
    for mi in 0..nm {
        let n_jp = r.text()?;
        let n_en = r.text()?;
        let dif = [r.f32()? as f64, r.f32()? as f64, r.f32()? as f64, r.f32()? as f64];
        r.take(12 + 4 + 12)?; // specular, shininess, ambient
        let flags = r.u8()?;
        r.take(16 + 4)?; // edge colour, edge size
        let tex = r.sidx(tsz)?;
        let _sphere = r.sidx(tsz)?;
        r.u8()?; // sphere mode
        let toon_shared = r.u8()?;
        if toon_shared == 0 {
            r.sidx(tsz)?;
        } else {
            r.u8()?;
        }
        r.text()?; // memo
        let count = r.i32()?.max(0) as usize;
        let base = load_tex(&mut model, tex);
        let mut alpha = AlphaMode::Opaque;
        if dif[3] < 0.99 {
            alpha = AlphaMode::Blend;
        } else if base.map(|b| image_has_alpha(&model.images[b])).unwrap_or(false) {
            alpha = AlphaMode::Mask;
        }
        let nm_ = if n_en.trim().is_empty() { n_jp } else { n_en };
        model.materials.push(SrcMat { name: if nm_.trim().is_empty() { format!("material{mi}") } else { nm_ }, base_color: dif, base_image: base, normal_image: None, alpha, cutoff: 0.5, double_sided: flags & 1 != 0 });
        ranges.push((start, count));
        hidden.push(dif[3] < 0.004);
        start += count;
    }
    // bones
    let nb = r.i32()?.max(0) as usize;
    for _ in 0..nb {
        let jp = r.text()?;
        let en = r.text()?;
        let pos = r.v3()?;
        let parent = r.sidx(bsz)?;
        r.i32()?; // layer
        let fl = r.u16()?;
        if fl & 0x1 != 0 {
            r.sidx(bsz)?;
        } else {
            r.take(12)?;
        }
        if fl & 0x300 != 0 {
            r.sidx(bsz)?;
            r.f32()?;
        }
        if fl & 0x400 != 0 {
            r.take(12)?;
        }
        if fl & 0x800 != 0 {
            r.take(24)?;
        }
        if fl & 0x2000 != 0 {
            r.i32()?;
        }
        if fl & 0x20 != 0 {
            r.sidx(bsz)?;
            r.i32()?;
            r.f32()?;
            let links = r.i32()?.max(0);
            for _ in 0..links {
                r.sidx(bsz)?;
                if r.u8()? != 0 {
                    r.take(24)?;
                }
            }
        }
        model.bones.push(SrcBone { name: jp, alt: if en.trim().is_empty() { None } else { Some(en) }, parent: (parent >= 0).then_some(parent as usize), head: [pos[0], pos[1], -pos[2]], humanoid: None });
    }
    // one mesh per material (vertices remapped), winding reversed by the Z flip
    let mut skipped: Vec<String> = Vec::new();
    for (mi, (s, c)) in ranges.iter().enumerate() {
        if hidden[mi] {
            if *c > 0 {
                skipped.push(model.materials[mi].name.clone());
            }
            continue;
        }
        let tris = &idx[(*s).min(idx.len())..(s + c).min(idx.len())];
        let mut map: std::collections::HashMap<u32, u32> = Default::default();
        let mut m = SrcMesh { name: model.materials[mi].name.clone(), material: mi, ..Default::default() };
        for t in tris.chunks_exact(3) {
            for &k in &[t[0], t[2], t[1]] {
                let v = *map.entry(k).or_insert_with(|| {
                    let src = &verts[(k as usize).min(verts.len().saturating_sub(1))];
                    m.positions.push(src.p);
                    m.normals.push(src.n);
                    m.uvs.push(src.uv);
                    let mut j = src.j;
                    for jj in &mut j {
                        *jj = (*jj).min(model.bones.len().saturating_sub(1));
                    }
                    m.joints.push(j);
                    m.weights.push(src.w);
                    (m.positions.len() - 1) as u32
                });
                m.indices.push(v);
            }
        }
        if !m.indices.is_empty() {
            model.meshes.push(m);
        }
    }
    if !skipped.is_empty() {
        model.warnings.push(format!("{} material(s) with diffuse alpha 0 not exported (MMD shows them through morphs only): {}", skipped.len(), skipped.join(", ")));
    }
    if model.bones.is_empty() {
        // props (weapons) are often exported without a skeleton: one root bone keeps the weight table valid
        model.bones.push(SrcBone { name: "root".into(), alt: None, parent: None, head: [0.0; 3], humanoid: None });
        model.warnings.push("PMX without bones: a single root bone was added".into());
    }
    Ok(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_truncated_files_fail_with_a_clear_message() {
        let dir = std::env::temp_dir().join(format!("skinfit_pmx_empty_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("vide.pmx");
        std::fs::write(&p, b"").unwrap();
        let e = load(&p).unwrap_err();
        assert!(e.contains("empty (0 bytes)"), "{e}");
        assert!(from_bytes(b"PM", Path::new("."), "x").unwrap_err().contains("truncated"));
        let bytes = crate::demo::pmx();
        let e = from_bytes(&bytes[..bytes.len() / 2], Path::new("."), "x").unwrap_err();
        assert!(e.contains("PMX"), "{e}");
        std::fs::remove_file(&p).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn material_with_alpha_zero_is_dropped() {
        let shown = from_bytes(&crate::demo::pmx_with_alpha(1.0), Path::new("."), "x").unwrap();
        assert!(!shown.meshes.is_empty());
        let hidden = from_bytes(&crate::demo::pmx_with_alpha(0.0), Path::new("."), "x").unwrap();
        assert!(hidden.meshes.is_empty());
        assert!(hidden.warnings.iter().any(|w| w.contains("alpha 0")));
    }
}
