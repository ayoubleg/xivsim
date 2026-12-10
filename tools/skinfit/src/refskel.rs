//! The target skeleton: read from a player glTF / GLB export of the race (the joints of its largest skin).
//! Nothing of it is copied into the repository; the user supplies the path.

use crate::gltf_in::Gltf;
use crate::math::*;
use serde_json::Value;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct RefBone {
    pub name: String,
    pub parent: Option<usize>,
    /// local transform as exported (kept verbatim for non-root bones)
    pub t: V3,
    pub q: [f64; 4],
    pub s: V3,
    pub world: M4,
}

#[derive(Clone, Debug, Default)]
pub struct RefSkel {
    pub bones: Vec<RefBone>,
}

impl RefSkel {
    pub fn index(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }
    pub fn head(&self, i: usize) -> V3 {
        translation(&self.bones[i].world)
    }
    pub fn load(path: &Path) -> Result<RefSkel, String> {
        let g = Gltf::open(path)?;
        RefSkel::from_gltf(&g)
    }

    pub fn from_gltf(g: &Gltf) -> Result<RefSkel, String> {
        let skin = g
            .skins()
            .iter()
            .max_by_key(|s| s.get("joints").and_then(Value::as_array).map_or(0, Vec::len))
            .ok_or("the reference skeleton file has no skin")?;
        let joints: Vec<usize> = skin.get("joints").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_u64().map(|v| v as usize)).collect()).unwrap_or_default();
        if joints.is_empty() {
            return Err("the reference skin has no joints".into());
        }
        let (world, parent) = g.node_worlds();
        let slot: std::collections::HashMap<usize, usize> = joints.iter().enumerate().map(|(i, &n)| (n, i)).collect();
        let mut bones = Vec::new();
        for &n in &joints {
            let node = g.nodes().get(n).ok_or("bad joint node")?;
            let arr = |k: &str, d: &[f64]| -> Vec<f64> { node.get(k).and_then(Value::as_array).map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).filter(|a: &Vec<f64>| a.len() == d.len()).unwrap_or_else(|| d.to_vec()) };
            let t = arr("translation", &[0.0; 3]);
            let q = arr("rotation", &[0.0, 0.0, 0.0, 1.0]);
            let s = arr("scale", &[1.0; 3]);
            let mut p = parent[n];
            let mut par = None;
            while let Some(pi) = p {
                if let Some(&b) = slot.get(&pi) {
                    par = Some(b);
                    break;
                }
                p = parent[pi];
            }
            bones.push(RefBone { name: g.node_name(n), parent: par, t: [t[0], t[1], t[2]], q: [q[0], q[1], q[2], q[3]], s: [s[0], s[1], s[2]], world: world[n] });
        }
        // a joint whose node carries a matrix instead of TRS, or whose non-joint ancestors move: fold into the root
        for b in bones.iter_mut() {
            if b.parent.is_none() {
                let (t, q, s) = decompose(&b.world);
                b.t = t;
                b.q = q;
                b.s = s;
            }
        }
        Ok(RefSkel { bones })
    }

    pub fn require(&self, names: &[&str]) -> Result<(), String> {
        let missing: Vec<&str> = names.iter().copied().filter(|n| self.index(n).is_none()).collect();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(format!("the reference skeleton lacks the bones {} (is it an export of a player of this race?)", missing.join(", ")))
        }
    }
}
