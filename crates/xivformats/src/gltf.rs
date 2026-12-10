//! A small glTF 2.0 reader (`.glb`, or `.gltf` with its buffers supplied by the caller), enough to load the Meddle
//! player exports and to compare our `.mdl` geometry with the `.glb` files the C# exporter wrote.
//!
//! Spec: Khronos glTF 2.0 (GLB container: 12-byte header `glTF`, version 2, length; chunks `JSON` then optional `BIN\0`;
//! accessors: `bufferView`, `byteOffset`, `componentType` 5120 i8 / 5121 u8 / 5122 i16 / 5123 u16 / 5125 u32 / 5126 f32,
//! `normalized`, `type` SCALAR..MAT4, `byteStride` of the buffer view, normalised integers mapped as in the spec's
//! "Animations / accessor normalization" table: `c / 127.0`, `c / 255.0`, `c / 32767.0`, `c / 65535.0`, signed values
//! clamped at -1). Sparse accessors (present in the Meddle exports) are applied over the dense data.
//!
//! The whole JSON document is kept (`json`): extras, extensions and anything this reader does not type stay readable.

use crate::{FormatError, Result};
use serde_json::Value;

const F: &str = "glTF";

/// Most values (`count` x components) of one accessor: 16 million, 64 MiB of f32. A skin's biggest (positions of 65 000 vertices, or the indices
/// of 100 000 triangles) is 300 000; the load caps of `skinshare::skinload` (250 000 vertices) are far under it. Only an accessor without a
/// buffer view (zero-filled) could ask for more than its buffer holds.
const MAX_ACCESSOR_FLOATS: usize = 1 << 24;

#[derive(Clone, Debug)]
pub struct Gltf {
    pub json: Value,
    /// Buffers by index (GLB: buffer 0 is the BIN chunk).
    pub buffers: Vec<Vec<u8>>,
}

/// An accessor read as f32 components (`count` x `components`, row-major). Integer data is converted to f32
/// (normalised when the accessor says so); exact for every integer below 2^24.
#[derive(Clone, Debug, PartialEq)]
pub struct AccessorData {
    pub count: usize,
    pub components: usize,
    pub component_type: u32,
    pub normalized: bool,
    pub data: Vec<f32>,
}

impl AccessorData {
    /// The components of element `i` (empty when `i` is out of range: the fields are public, nothing here indexes without a check).
    pub fn get(&self, i: usize) -> &[f32] {
        let (a, b) = (i.checked_mul(self.components), i.checked_add(1).and_then(|n| n.checked_mul(self.components)));
        a.zip(b).and_then(|(a, b)| self.data.get(a..b)).unwrap_or(&[])
    }
    pub fn vec3(&self) -> Vec<[f32; 3]> {
        (0..self.count).map(|i| {
            let g = self.get(i);
            [*g.first().unwrap_or(&0.0), *g.get(1).unwrap_or(&0.0), *g.get(2).unwrap_or(&0.0)]
        }).collect()
    }
    pub fn vec4(&self) -> Vec<[f32; 4]> {
        (0..self.count).map(|i| {
            let g = self.get(i);
            [*g.first().unwrap_or(&0.0), *g.get(1).unwrap_or(&0.0), *g.get(2).unwrap_or(&0.0), *g.get(3).unwrap_or(&0.0)]
        }).collect()
    }
    pub fn vec2(&self) -> Vec<[f32; 2]> {
        (0..self.count).map(|i| {
            let g = self.get(i);
            [*g.first().unwrap_or(&0.0), *g.get(1).unwrap_or(&0.0)]
        }).collect()
    }
}

/// One mesh primitive: attribute name -> accessor index, indices accessor, material index, raw JSON.
#[derive(Clone, Debug)]
pub struct Primitive {
    pub attributes: Vec<(String, usize)>,
    pub indices: Option<usize>,
    pub material: Option<usize>,
    pub mode: u32,
    pub json: Value,
}

impl Primitive {
    pub fn attribute(&self, name: &str) -> Option<usize> {
        self.attributes.iter().find(|(n, _)| n == name).map(|(_, i)| *i)
    }
}

/// glTF URIs are RFC 3986 references: `%XX` escapes are decoded (bytes, then UTF-8) before the file is looked up
/// (the Meddle export of a name with accents writes `R%C3%B4deurvip%C3%A8re.bin`).
pub fn percent_decode(uri: &str) -> String {
    let b = uri.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn bad(m: impl Into<String>) -> FormatError {
    FormatError::invalid(F, m)
}

fn uint(v: &Value, key: &str) -> Option<usize> {
    v.get(key).and_then(Value::as_u64).map(|x| x as usize)
}

impl Gltf {
    /// Parses a binary `.glb`. Buffers with a `uri` other than the BIN chunk are resolved by `external`.
    pub fn from_glb(bytes: &[u8], external: &dyn Fn(&str) -> Result<Vec<u8>>) -> Result<Self> {
        if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
            return Err(bad("not a GLB (magic)"));
        }
        let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if version != 2 {
            return Err(FormatError::unsupported(F, format!("GLB version {version}")));
        }
        let total = (u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize).min(bytes.len());
        let mut pos = 12usize;
        let mut json = None;
        let mut bin = None;
        while pos.saturating_add(8) <= total {
            let len = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
            let ty = &bytes[pos + 4..pos + 8];
            let data = (pos + 8).checked_add(len).and_then(|end| bytes.get(pos + 8..end)).ok_or_else(|| bad("GLB chunk past the end"))?;
            match ty {
                b"JSON" => json = Some(data),
                b"BIN\0" => bin = Some(data.to_vec()),
                _ => {}
            }
            pos += 8 + len;
        }
        let json: Value = serde_json::from_slice(json.ok_or_else(|| bad("GLB without a JSON chunk"))?).map_err(|e| bad(e.to_string()))?;
        let buffers = Self::load_buffers(&json, &mut bin, external)?;
        Ok(Gltf { json, buffers })
    }

    /// Parses a `.gltf` JSON document; `external` returns the bytes of each buffer `uri` (relative to the document).
    pub fn from_json(bytes: &[u8], external: &dyn Fn(&str) -> Result<Vec<u8>>) -> Result<Self> {
        let json: Value = serde_json::from_slice(bytes).map_err(|e| bad(e.to_string()))?;
        let buffers = Self::load_buffers(&json, &mut None, external)?;
        Ok(Gltf { json, buffers })
    }

    fn load_buffers(json: &Value, bin: &mut Option<Vec<u8>>, external: &dyn Fn(&str) -> Result<Vec<u8>>) -> Result<Vec<Vec<u8>>> {
        let mut out = Vec::new();
        for b in json.get("buffers").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
            match b.get("uri").and_then(Value::as_str) {
                Some(uri) if uri.starts_with("data:") => return Err(FormatError::unsupported(F, "data: URI buffers")),
                Some(uri) => out.push(external(&percent_decode(uri))?),
                None => out.push(bin.take().ok_or_else(|| bad("buffer without uri and no BIN chunk"))?),
            }
        }
        Ok(out)
    }

    fn array(&self, key: &str) -> &[Value] {
        self.json.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
    }
    pub fn accessors(&self) -> &[Value] {
        self.array("accessors")
    }
    pub fn meshes(&self) -> &[Value] {
        self.array("meshes")
    }
    pub fn materials(&self) -> &[Value] {
        self.array("materials")
    }
    pub fn nodes(&self) -> &[Value] {
        self.array("nodes")
    }
    pub fn skins(&self) -> &[Value] {
        self.array("skins")
    }
    pub fn images(&self) -> &[Value] {
        self.array("images")
    }

    /// Primitives of a mesh.
    pub fn primitives(&self, mesh: usize) -> Result<Vec<Primitive>> {
        let m = self.meshes().get(mesh).ok_or_else(|| bad(format!("mesh {mesh} out of range")))?;
        let mut out = Vec::new();
        for p in m.get("primitives").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
            let mut attributes: Vec<(String, usize)> = p
                .get("attributes")
                .and_then(Value::as_object)
                .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_u64()? as usize))).collect())
                .unwrap_or_default();
            attributes.sort();
            out.push(Primitive {
                attributes,
                indices: uint(p, "indices"),
                material: uint(p, "material"),
                mode: uint(p, "mode").unwrap_or(4) as u32,
                json: p.clone(),
            });
        }
        Ok(out)
    }

    /// Reads an accessor.
    pub fn accessor(&self, index: usize) -> Result<AccessorData> {
        let a = self.accessors().get(index).ok_or_else(|| bad(format!("accessor {index} out of range")))?;
        let count = uint(a, "count").ok_or_else(|| bad("accessor without count"))?;
        let ct = uint(a, "componentType").ok_or_else(|| bad("accessor without componentType"))? as u32;
        let normalized = a.get("normalized").and_then(Value::as_bool).unwrap_or(false);
        let components = match a.get("type").and_then(Value::as_str) {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") | Some("MAT2") => 4,
            Some("MAT3") => 9,
            Some("MAT4") => 16,
            t => return Err(bad(format!("accessor type {t:?}"))),
        };
        let csize = match ct {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return Err(bad(format!("component type {ct}"))),
        };
        // dense part: from the buffer view, or zeros without one (spec)
        let floats = count.checked_mul(components).filter(|&n| n <= MAX_ACCESSOR_FLOATS).ok_or_else(|| bad(format!("accessor {index}: {count} elements of {components} components (at most {MAX_ACCESSOR_FLOATS} values)")))?;
        let mut data = match uint(a, "bufferView") {
            None => vec![0.0; floats],
            Some(view_index) => {
                let off = uint(a, "byteOffset").unwrap_or(0);
                self.read_elements(index, view_index, off, count, components, ct, csize, normalized, true)?
            }
        };
        // sparse substitution (spec 3.6.2.3): `count` indices (u8/u16/u32) and as many elements
        if let Some(sp) = a.get("sparse") {
            let n = uint(sp, "count").ok_or_else(|| bad("sparse without count"))?;
            let ix = sp.get("indices").ok_or_else(|| bad("sparse without indices"))?;
            let ict = uint(ix, "componentType").ok_or_else(|| bad("sparse indices type"))? as u32;
            let isize = match ict {
                5121 => 1,
                5123 => 2,
                5125 => 4,
                _ => return Err(bad(format!("sparse index type {ict}"))),
            };
            let iview = uint(ix, "bufferView").ok_or_else(|| bad("sparse indices view"))?;
            let idx = self.read_elements(index, iview, uint(ix, "byteOffset").unwrap_or(0), n, 1, ict, isize, false, false)?;
            let vals = sp.get("values").ok_or_else(|| bad("sparse without values"))?;
            let vview = uint(vals, "bufferView").ok_or_else(|| bad("sparse values view"))?;
            let v = self.read_elements(index, vview, uint(vals, "byteOffset").unwrap_or(0), n, components, ct, csize, normalized, false)?;
            for (s, &i) in idx.iter().enumerate() {
                let i = i as usize;
                if i >= count {
                    return Err(bad(format!("accessor {index}: sparse index {i} >= count {count}")));
                }
                // `i` < `count` and `s` < the sparse count, whose arrays were read with exactly that many elements: both ranges exist
                if let (Some(dst), Some(src)) = (data.get_mut(i * components..(i + 1) * components), v.get(s * components..(s + 1) * components)) {
                    dst.copy_from_slice(src);
                }
            }
        }
        Ok(AccessorData { count, components, component_type: ct, normalized, data })
    }

    /// `count` elements of `components` components from a buffer view (its `byteStride` applies when `strided`:
    /// sparse index and value arrays are tightly packed).
    #[allow(clippy::too_many_arguments)]
    fn read_elements(
        &self,
        index: usize,
        view_index: usize,
        byte_offset: usize,
        count: usize,
        components: usize,
        ct: u32,
        csize: usize,
        normalized: bool,
        strided: bool,
    ) -> Result<Vec<f32>> {
        let view = self.array("bufferViews").get(view_index).ok_or_else(|| bad(format!("buffer view {view_index}")))?;
        let buffer = self.buffers.get(uint(view, "buffer").unwrap_or(0)).ok_or_else(|| bad("buffer index"))?;
        let tight = csize * components;
        let stride = if strided { uint(view, "byteStride").filter(|&s| s > 0) } else { None }.unwrap_or(tight);
        // Checked before anything is reserved (all in u64: a count, offset or stride of the file cannot wrap, even on a 32-bit target). The
        // elements of an accessor are distinct bytes of the buffer (a stride under the element size is refused), so what is reserved
        // never exceeds the buffer.
        let past = || bad(format!("accessor {index} reads past its buffer"));
        if stride < tight {
            return Err(bad(format!("accessor {index}: stride {stride} under the element size {tight}")));
        }
        let first = (uint(view, "byteOffset").unwrap_or(0) as u64).checked_add(byte_offset as u64).ok_or_else(past)?;
        if count > 0 {
            let last = (count as u64 - 1).checked_mul(stride as u64).and_then(|d| d.checked_add(first)).and_then(|d| d.checked_add(tight as u64)).ok_or_else(past)?;
            if last > buffer.len() as u64 {
                return Err(past());
            }
        }
        let base = first as usize;
        let mut data = Vec::with_capacity(count * components);
        for i in 0..count {
            for k in 0..components {
                let o = base + i * stride + k * csize;
                let b = buffer.get(o..o + csize).ok_or_else(past)?;
                let v = match ct {
                    5120 => {
                        let x = b[0] as i8 as f32;
                        if normalized { (x / 127.0).max(-1.0) } else { x }
                    }
                    5121 => {
                        let x = b[0] as f32;
                        if normalized { x / 255.0 } else { x }
                    }
                    5122 => {
                        let x = i16::from_le_bytes([b[0], b[1]]) as f32;
                        if normalized { (x / 32767.0).max(-1.0) } else { x }
                    }
                    5123 => {
                        let x = u16::from_le_bytes([b[0], b[1]]) as f32;
                        if normalized { x / 65535.0 } else { x }
                    }
                    5125 => u32::from_le_bytes(b.try_into().unwrap()) as f32,
                    _ => f32::from_le_bytes(b.try_into().unwrap()),
                };
                data.push(v);
            }
        }
        Ok(data)
    }

    /// Indices of a primitive as `u32` (exact: read directly, not through f32). Without indices: 0..vertex count.
    pub fn indices(&self, p: &Primitive) -> Result<Vec<u32>> {
        let Some(ix) = p.indices else {
            let n = p.attribute("POSITION").map(|a| self.accessor(a).map(|d| d.count)).transpose()?.unwrap_or(0);
            return Ok((0..n as u32).collect());
        };
        let a = self.accessors().get(ix).ok_or_else(|| bad(format!("indices accessor {ix} out of range")))?;
        let ct = uint(a, "componentType").unwrap_or(0);
        let count = uint(a, "count").unwrap_or(0);
        let view = self.array("bufferViews").get(uint(a, "bufferView").ok_or_else(|| bad("indices without view"))?).ok_or_else(|| bad("view"))?;
        let buffer = self.buffers.get(uint(view, "buffer").unwrap_or(0)).ok_or_else(|| bad("buffer index"))?;
        let size = match ct {
            5121 => 1,
            5123 => 2,
            5125 => 4,
            _ => return Err(bad(format!("index component type {ct}"))),
        };
        // the indices are distinct bytes of the buffer: the whole run is checked (in u64) before the first one is read
        let first = (uint(view, "byteOffset").unwrap_or(0) as u64).saturating_add(uint(a, "byteOffset").unwrap_or(0) as u64);
        let end = (count as u64).saturating_mul(size as u64).saturating_add(first);
        if end > buffer.len() as u64 {
            return Err(bad("indices past the buffer"));
        }
        let base = first as usize;
        (0..count)
            .map(|i| {
                let o = base + i * size;
                let b = buffer.get(o..o + size).ok_or_else(|| bad("indices past the buffer"))?;
                Ok(match size {
                    1 => b[0] as u32,
                    2 => u16::from_le_bytes([b[0], b[1]]) as u32,
                    _ => u32::from_le_bytes(b.try_into().unwrap()),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
        let mut j = json.as_bytes().to_vec();
        while j.len() % 4 != 0 {
            j.push(b' ');
        }
        let mut b = bin.to_vec();
        while b.len() % 4 != 0 {
            b.push(0);
        }
        let mut d = b"glTF".to_vec();
        d.extend(2u32.to_le_bytes());
        d.extend(((12 + 8 + j.len() + 8 + b.len()) as u32).to_le_bytes());
        d.extend((j.len() as u32).to_le_bytes());
        d.extend(b"JSON");
        d.extend(&j);
        d.extend((b.len() as u32).to_le_bytes());
        d.extend(b"BIN\0");
        d.extend(&b);
        d
    }

    #[test]
    fn reads_strided_normalised_accessors_and_indices() {
        // 2 vertices, interleaved: f32 x, u8 normalised w (stride 8)
        let mut bin = Vec::new();
        for (x, w) in [(1.5f32, 255u8), (-2.0, 51)] {
            bin.extend(x.to_le_bytes());
            bin.extend([w, 0, 0, 0]);
        }
        bin.extend([0u16, 1, 1].iter().flat_map(|i| i.to_le_bytes()));
        let json = r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":22}],
          "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":16,"byteStride":8},{"buffer":0,"byteOffset":16,"byteLength":6}],
          "accessors":[{"bufferView":0,"componentType":5126,"count":2,"type":"SCALAR"},
                       {"bufferView":0,"byteOffset":4,"componentType":5121,"normalized":true,"count":2,"type":"SCALAR"},
                       {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],
          "meshes":[{"primitives":[{"attributes":{"POSITION":0,"WEIGHTS_0":1},"indices":2}]}]}"#;
        let g = Gltf::from_glb(&glb(json, &bin), &|_| Err(FormatError::NotFound("x".into()))).unwrap();
        assert_eq!(g.accessor(0).unwrap().data, vec![1.5, -2.0]);
        assert_eq!(g.accessor(1).unwrap().data, vec![1.0, 0.2]);
        let p = &g.primitives(0).unwrap()[0];
        assert_eq!(g.indices(p).unwrap(), vec![0, 1, 1]);
        assert_eq!(p.attribute("WEIGHTS_0"), Some(1));
    }

    #[test]
    fn sparse_accessor_and_uri_decoding() {
        // dense: none (zeros); sparse: 1 index (u8 = 2), value 7.0
        let mut bin = vec![2u8, 0, 0, 0];
        bin.extend(7f32.to_le_bytes());
        let json = r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":8}],
          "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":1},{"buffer":0,"byteOffset":4,"byteLength":4}],
          "accessors":[{"componentType":5126,"count":3,"type":"SCALAR",
             "sparse":{"count":1,"indices":{"bufferView":0,"componentType":5121},"values":{"bufferView":1}}}]}"#;
        let g = Gltf::from_glb(&glb(json, &bin), &|_| Err(FormatError::NotFound("x".into()))).unwrap();
        assert_eq!(g.accessor(0).unwrap().data, vec![0.0, 0.0, 7.0]);
        assert_eq!(percent_decode("R%C3%B4deur%20x.bin"), "Rôdeur x.bin");
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("%zz%41"), "%zzA");
    }
}
