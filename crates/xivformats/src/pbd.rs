//! `chara/xls/bonedeformer/human.pbd`: what a body (race, tribe, gender: character code `c0501` = 501) moves of the body
//! it is built on.
//!
//! Layout (checked on the DSR pack's file, `tests/pbd.rs`; the field list follows the public `ironworks` reader, MIT,
//! and XIViewer's `viewer/src/assets/viewers/mdl/deform.rs`, MIT, read only for the rules, nothing copied):
//!
//! - `u32 n`, then `n` deformers of 12 bytes: `u16 id` (the code as a number: 101, 501), `u16 node`, `i32 offset`
//!   (from the start of the file, 0 for the root body that carries nothing), `f32 scale`;
//! - then `n` tree nodes of 8 bytes: `u16 parent`, `u16 first child`, `u16 next sibling`, `u16 deformer` (65535 = none);
//! - a deformer's data at its offset: `u32 count`, `count` `u16` name offsets (from the data start), padding to 4, `count`
//!   matrices of 12 `f32`, then the NUL-terminated bone names. The matrices are 3 rows of 4 (rotation / scale | translation),
//!   row-major: a point `p` goes to `M * (p, 1)`. Verified on the bytes: `n_root` is the identity, `n_hara` of c0501 has
//!   its translation in the 4th column (0.148 up), `j_sebo_a` a scale of about 1.06 / 1.20 / 0.98.

use std::collections::BTreeMap;

use crate::{FormatError, Result};

const F: &str = "PBD";
const NONE: u16 = 0xFFFF;

/// A 3x4 affine transform, 3 rows of `[x, y, z, translation]` (the file's layout).
pub type Affine = [[f32; 4]; 3];

pub const IDENTITY: Affine = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

/// `a` after `b`: `(a o b)(p) = a(b(p))`.
pub fn compose(a: &Affine, b: &Affine) -> Affine {
    let mut o = [[0.0f32; 4]; 3];
    for r in 0..3 {
        for c in 0..4 {
            o[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
        o[r][3] += a[r][3];
    }
    o
}

/// One body's deformer.
#[derive(Clone, Debug)]
pub struct Deformer {
    /// the character code as a number (501 = `c0501`)
    pub id: u16,
    /// the code this body is built on (`None` = the root)
    pub parent: Option<u16>,
    pub scale: f32,
    /// bone name -> what this body moves of its parent's
    pub bones: BTreeMap<String, Affine>,
}

#[derive(Clone, Debug, Default)]
pub struct PbdFile {
    pub deformers: Vec<Deformer>,
}

fn u16_at(d: &[u8], o: usize) -> Result<u16> {
    d.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| FormatError::invalid(F, format!("read past the end at {o}")))
}
fn u32_at(d: &[u8], o: usize) -> Result<u32> {
    d.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| FormatError::invalid(F, format!("read past the end at {o}")))
}
fn f32_at(d: &[u8], o: usize) -> Result<f32> {
    u32_at(d, o).map(f32::from_bits)
}

impl PbdFile {
    pub fn parse(d: &[u8]) -> Result<PbdFile> {
        let n = u32_at(d, 0)? as usize;
        if n == 0 || n > 4096 {
            return Err(FormatError::invalid(F, format!("{n} deformers")));
        }
        let nodes_at = 4 + 12 * n;
        // (id, node, offset, scale) of each deformer, then the nodes' (parent, deformer)
        let mut raw = Vec::with_capacity(n);
        for i in 0..n {
            let o = 4 + 12 * i;
            raw.push((u16_at(d, o)?, u16_at(d, o + 2)?, u32_at(d, o + 4)? as usize, f32_at(d, o + 8)?));
        }
        let mut nodes = Vec::with_capacity(n);
        for i in 0..n {
            let o = nodes_at + 8 * i;
            nodes.push((u16_at(d, o)?, u16_at(d, o + 6)?));
        }
        let mut deformers = Vec::with_capacity(n);
        for &(id, node, offset, scale) in &raw {
            let parent = nodes
                .get(node as usize)
                .map(|n| n.0)
                .filter(|p| *p != NONE)
                .and_then(|p| nodes.get(p as usize))
                .and_then(|p| raw.get(p.1 as usize))
                .map(|r| r.0);
            let mut bones = BTreeMap::new();
            if offset != 0 {
                let count = u32_at(d, offset)? as usize;
                if count > 1024 {
                    return Err(FormatError::invalid(F, format!("deformer {id}: {count} bones")));
                }
                let mats = offset + ((4 + 2 * count) + 3) / 4 * 4;
                for b in 0..count {
                    let name_at = offset + u16_at(d, offset + 4 + 2 * b)? as usize;
                    if b == 0 && name_at != mats + 48 * count {
                        return Err(FormatError::invalid(F, format!("deformer {id}: the names do not follow the matrices ({name_at} != {})", mats + 48 * count)));
                    }
                    let end = d.get(name_at..).and_then(|s| s.iter().position(|c| *c == 0)).ok_or_else(|| FormatError::invalid(F, format!("deformer {id}: bone name {b} is not terminated")))?;
                    let name = String::from_utf8_lossy(&d[name_at..name_at + end]).into_owned();
                    let mut m = IDENTITY;
                    for (k, v) in m.iter_mut().flatten().enumerate() {
                        *v = f32_at(d, mats + 48 * b + 4 * k)?;
                    }
                    bones.insert(name, m);
                }
            }
            deformers.push(Deformer { id, parent, scale, bones });
        }
        Ok(PbdFile { deformers })
    }

    pub fn deformer(&self, id: u16) -> Option<&Deformer> {
        self.deformers.iter().find(|d| d.id == id)
    }

    /// `code` and the codes it is built on, nearest first.
    pub fn lineage(&self, code: u16) -> Vec<u16> {
        let mut out = vec![code];
        while let Some(p) = self.deformer(*out.last().unwrap()).and_then(|d| d.parent) {
            if out.contains(&p) {
                break;
            }
            out.push(p);
        }
        out
    }

    /// What carries a model made for body `from` onto body `to`, per bone: the steps of the deformers from `to` up to
    /// (not including) `from`, applied from the one nearest `from` outwards. `None` when `from` is not in `to`'s lineage
    /// or is `to` itself; the bones no step names are not in the map (they do not move).
    pub fn between(&self, from: u16, to: u16) -> Option<BTreeMap<String, Affine>> {
        let mut steps: Vec<&Deformer> = Vec::new();
        for code in self.lineage(to) {
            if code == from {
                if steps.is_empty() {
                    return None;
                }
                let mut moved: BTreeMap<String, Affine> = BTreeMap::new();
                for step in steps.iter().rev() {
                    for (bone, m) in &step.bones {
                        let held = moved.entry(bone.clone()).or_insert(IDENTITY);
                        *held = compose(m, held);
                    }
                }
                return Some(moved);
            }
            steps.push(self.deformer(code)?);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deformer(id: u16, parent: Option<u16>, bone: &str, sx: f32, tx: f32) -> Deformer {
        let mut m = IDENTITY;
        m[0][0] = sx;
        m[0][3] = tx;
        Deformer { id, parent, scale: 1.0, bones: BTreeMap::from([(bone.to_string(), m)]) }
    }

    #[test]
    fn steps_compose_from_the_body_it_is_built_on() {
        let f = PbdFile { deformers: vec![deformer(101, None, "x", 1.0, 0.0), deformer(201, Some(101), "x", 0.5, 0.0), deformer(1001, Some(201), "x", 3.0, 1.0)] };
        assert_eq!(f.lineage(1001), vec![1001, 201, 101]);
        let m = f.between(101, 1001).unwrap()["x"];
        // p = 2: 201 halves it (1), then 1001 triples and adds 1 (4)
        assert!((m[0][0] * 2.0 + m[0][3] - 4.0).abs() < 1e-6);
        assert!(f.between(1001, 1001).is_none());
        assert!(f.between(1001, 101).is_none());
    }

    #[test]
    fn rejects_garbage() {
        assert!(PbdFile::parse(&[1, 0, 0, 0]).is_err());
        assert!(PbdFile::parse(&[]).is_err());
    }
}
