//! Havok binary tagfile (version 3), the payload of `.sklb` and `.pap` files.
//!
//! Layout as handled by the trusted C# reader (`Waju-Sims/tools/XivExport/Anim/Havok/TagfileReader.cs` and
//! `HkObject.cs`; see docs/tech/xivformats.md "Animations" for the licence note):
//!
//! - two little-endian u32 signatures `CAB00D1E`, `D011FACE`;
//! - then a stream of tags, each a packed int: 1 file info (packed version, must be 3), 2 type definition,
//!   4 remembered object, 7 end of file. Tags 3 (object), 5 (back reference) and 6 (null object) are rejected, as in
//!   the C# reader (none appear in the game's files read so far).
//! - packed int: first byte bit 0 = sign, bits 1..6 = the 6 low bits of the magnitude, bit 7 = continue; each next
//!   byte adds 7 bits (bit 7 = continue).
//! - string: packed length; a negative length `-k` names the k-th remembered string (the list starts as
//!   `["string", ""]`), else `length` UTF-8 bytes that are appended to the list.
//! - type: name, packed version, packed parent type index, packed member count, then per member: name, packed type
//!   bits, packed tuple size when the tuple flag is set, class name (string) when the base type is object or struct.
//!   The remembered type list starts with the type `object` (no members). A type's members are its parent's members
//!   followed by its own.
//! - object: packed type index, a bit field (one bit per member, `ceil(n / 8)` bytes, LSB first) telling which
//!   members are stored, then the stored values. Absent members take a default (empty array, zero vector, 0, null
//!   reference).
//! - value by base type (bits & 0x0f): 1 byte, 2 packed int, 3 f32, 4/5/6/7 vectors of 4/8/12/16 f32, 8 object
//!   reference (packed index into the remembered objects, resolved after the whole file is read; index 0 is the
//!   placeholder object made by the file-info tag), 9 struct (inline: its own member bit field, then its stored
//!   members), 10 string. Flag 0x10 = array (packed length first); flag 0x20 = tuple.
//! - arrays: strings, object references, bytes, f32 and vectors one after the other; packed ints are preceded by one
//!   extra packed int (element type, unused); arrays of structs are stored as a structure of arrays: one member bit
//!   field for the whole array, then, for each stored member, an array of `length` values of that member.
//!
//! The root object is the first remembered object (remembered index 1).

use crate::{FormatError, Result};

const F: &str = "Havok tagfile";

const SIGNATURE_1: u32 = 0xCAB0_0D1E;
const SIGNATURE_2: u32 = 0xD011_FACE;

const TAG_FILE_INFO: i32 = 1;
const TAG_TYPE: i32 = 2;
const TAG_OBJECT_REMEMBER: i32 = 4;
const TAG_FILE_END: i32 = 7;

/// Base value types and flags of the member type bits.
pub mod kind {
    pub const EMPTY: u32 = 0;
    pub const BYTE: u32 = 1;
    pub const INT: u32 = 2;
    pub const REAL: u32 = 3;
    pub const VEC4: u32 = 4;
    pub const VEC8: u32 = 5;
    pub const VEC12: u32 = 6;
    pub const VEC16: u32 = 7;
    pub const OBJECT: u32 = 8;
    pub const STRUCT: u32 = 9;
    pub const STRING: u32 = 10;
    pub const ARRAY: u32 = 0x10;
    pub const TUPLE: u32 = 0x20;

    pub fn base(bits: u32) -> u32 {
        bits & 0x0f
    }
    pub fn is_array(bits: u32) -> bool {
        bits & ARRAY != 0
    }
    pub fn is_tuple(bits: u32) -> bool {
        bits & TUPLE != 0
    }
    /// Float count of a vector base type, `None` for the other types.
    pub fn vec_size(bits: u32) -> Option<usize> {
        match base(bits) {
            VEC4 => Some(4),
            VEC8 => Some(8),
            VEC12 => Some(12),
            VEC16 => Some(16),
            _ => None,
        }
    }
}

/// One member of a class.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub name: String,
    pub bits: u32,
    pub tuple_size: i32,
    /// Class name of object and struct members.
    pub class_name: Option<String>,
}

/// A class: name, version, parent and its own members.
#[derive(Clone, Debug, PartialEq)]
pub struct Class {
    pub name: String,
    pub version: i32,
    /// Index of the parent in [`Tagfile::classes`] (0 = `object`, the implicit root type).
    pub parent: usize,
    pub own_members: Vec<Member>,
    /// Parent members followed by the own members.
    pub members: Vec<Member>,
}

/// Index of an object in [`Tagfile::objects`].
pub type ObjId = usize;

/// A member value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Byte and packed int values.
    Int(i64),
    Real(f32),
    String(String),
    /// VEC4 / VEC8 / VEC12 / VEC16.
    Vec(Vec<f32>),
    /// An object (resolved reference, or an inline struct). `None` = null reference (remembered index 0).
    Object(Option<ObjId>),
    Array(Vec<Value>),
}

/// One object: its class and its member values (`None` = not stored and no default exists).
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub class: usize,
    pub fields: Vec<Option<Value>>,
}

/// A whole tagfile: every class, every object (remembered or inline struct) and the root.
#[derive(Clone, Debug)]
pub struct Tagfile {
    pub version: i32,
    pub classes: Vec<Class>,
    pub objects: Vec<Object>,
    pub root: ObjId,
}

/// Unresolved value as read; references become [`Value::Object`] once every object is known.
enum Raw {
    Done(Value),
    Ref(i32),
    Struct(ObjId),
    Array(Vec<Raw>),
}

/// Bounds of a tagfile from an untrusted source (docs/tech/skin-share.md, audit). The 17 skeletons and 664 animations of the packs hold at most
/// 1067 objects, 36 classes and 21 members per class, so these are 60, 28 and 12 times the largest real values.
const MAX_OBJECTS: usize = 65_536;
const MAX_CLASSES: usize = 1024;
const MAX_MEMBERS: usize = 256;
/// Objects times members of their class (each is a stored slot): 256 times the real maximum of about 12 000.
const MAX_SLOTS: usize = 1 << 20;
/// Nesting of structs inside structs (a class may name itself as a member type: without a bound the recursion runs to the end of the file).
const MAX_DEPTH: u32 = 32;

struct Reader<'a> {
    d: &'a [u8],
    pos: usize,
    depth: u32,
    slots: usize,
    version: i32,
    strings: Vec<String>,
    classes: Vec<Class>,
    /// Remembered objects (index 0 = the file-info placeholder, `None`).
    remembered: Vec<Option<ObjId>>,
    objects: Vec<Object>,
    raw_fields: Vec<Vec<Option<Raw>>>,
}

impl<'a> Reader<'a> {
    fn err(&self, m: impl Into<String>) -> FormatError {
        FormatError::invalid(F, format!("{} (offset {})", m.into(), self.pos))
    }
    fn byte(&mut self) -> Result<u8> {
        let b = *self.d.get(self.pos).ok_or_else(|| self.err("file ends early"))?;
        self.pos += 1;
        Ok(b)
    }
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.d.len()).ok_or_else(|| self.err(format!("file ends inside {n} bytes")))?;
        let s = &self.d[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    fn packed(&mut self) -> Result<i32> {
        let mut b = self.byte()?;
        let mut result: u32 = ((b & 0x7f) >> 1) as u32;
        let neg = b & 1 == 1;
        let mut shift = 6u32;
        while b & 0x80 != 0 {
            b = self.byte()?;
            if shift < 32 {
                result |= ((b & 0x7f) as u32) << shift;
            }
            shift += 7;
        }
        Ok(if neg { (result as i32).wrapping_neg() } else { result as i32 })
    }
    fn string(&mut self) -> Result<String> {
        let len = self.packed()?;
        if len < 0 {
            let k = len.unsigned_abs() as usize;
            return self.strings.get(k).cloned().ok_or_else(|| self.err(format!("string back reference {k} out of range")));
        }
        let s = String::from_utf8_lossy(self.bytes(len as usize)?).into_owned();
        self.strings.push(s.clone());
        Ok(s)
    }
    fn bit_field(&mut self, n: usize) -> Result<Vec<bool>> {
        let bytes = self.bytes(n.div_ceil(8))?;
        Ok((0..n).map(|i| (bytes[i / 8] >> (i % 8)) & 1 == 1).collect())
    }
    fn floats(&mut self, n: usize) -> Result<Vec<f32>> {
        (0..n).map(|_| self.f32()).collect()
    }
    fn find_class(&self, name: &str) -> Result<usize> {
        self.classes.iter().position(|c| c.name == name).ok_or_else(|| self.err(format!("unknown class '{name}'")))
    }
    fn new_object(&mut self, class: usize) -> Result<ObjId> {
        let n = self.classes[class].members.len();
        self.slots = self.slots.saturating_add(n.max(1));
        if self.objects.len() >= MAX_OBJECTS || self.slots > MAX_SLOTS {
            return Err(self.err(format!("more than {MAX_OBJECTS} objects or {MAX_SLOTS} member slots")));
        }
        self.objects.push(Object { class, fields: vec![None; n] });
        self.raw_fields.push((0..n).map(|_| None).collect());
        Ok(self.objects.len() - 1)
    }

    fn read_type(&mut self) -> Result<Class> {
        let name = self.string()?;
        let version = self.packed()?;
        let parent = self.packed()?;
        let count = self.packed()?;
        let parent = usize::try_from(parent).ok().filter(|&p| p < self.classes.len()).ok_or_else(|| self.err(format!("class '{name}': parent {parent} out of range")))?;
        if self.classes.len() >= MAX_CLASSES || count.max(0) as usize > MAX_MEMBERS {
            return Err(self.err(format!("class '{name}': {count} members, or more than {MAX_CLASSES} classes")));
        }
        let mut own = Vec::new();
        for _ in 0..count.max(0) {
            let mname = self.string()?;
            let bits = self.packed()? as u32;
            let tuple_size = if kind::is_tuple(bits) { self.packed()? } else { 0 };
            let class_name = matches!(kind::base(bits), kind::OBJECT | kind::STRUCT).then(|| self.string()).transpose()?;
            own.push(Member { name: mname, bits, tuple_size, class_name });
        }
        let mut members = self.classes[parent].members.clone();
        members.extend(own.iter().cloned());
        if members.len() > MAX_MEMBERS {
            return Err(self.err(format!("class '{name}': {} members with its parents'", members.len())));
        }
        Ok(Class { name, version, parent, own_members: own, members })
    }

    fn read_object(&mut self) -> Result<ObjId> {
        let t = self.packed()?;
        let class = usize::try_from(t).ok().filter(|&c| c < self.classes.len()).ok_or_else(|| self.err(format!("object type {t} out of range")))?;
        let members = self.classes[class].members.clone();
        let exists = self.bit_field(members.len())?;
        let id = self.new_object(class)?;
        for (i, m) in members.iter().enumerate() {
            let v = if exists[i] { Some(self.read_value(m)?) } else { default_value(m.bits).map(Raw::Done) };
            self.raw_fields[id][i] = v;
        }
        Ok(id)
    }

    fn read_value(&mut self, m: &Member) -> Result<Raw> {
        self.depth += 1;
        let r = if self.depth > MAX_DEPTH { Err(self.err(format!("member '{}': structs nested deeper than {MAX_DEPTH}", m.name))) } else { self.read_value_at_depth(m) };
        self.depth -= 1;
        r
    }

    fn read_array(&mut self, m: &Member, len: usize) -> Result<Vec<Raw>> {
        self.depth += 1;
        let r = if self.depth > MAX_DEPTH { Err(self.err(format!("member '{}': structs nested deeper than {MAX_DEPTH}", m.name))) } else { self.read_array_at_depth(m, len) };
        self.depth -= 1;
        r
    }

    fn read_value_at_depth(&mut self, m: &Member) -> Result<Raw> {
        let bits = m.bits;
        if kind::is_array(bits) {
            let len = self.packed()?;
            if kind::base(bits) == kind::OBJECT && m.class_name.is_none() {
                return Err(self.err(format!("object array member '{}' has no class name", m.name)));
            }
            let len = usize::try_from(len).map_err(|_| self.err(format!("member '{}': negative array length {len}", m.name)))?;
            // corrupt lengths would allocate without bound (struct arrays may store 0 bytes per element, hence the slack)
            if len > (self.d.len() - self.pos) * 8 + 4096 {
                return Err(self.err(format!("member '{}': array length {len} exceeds the file", m.name)));
            }
            return self.read_array(m, len).map(Raw::Array);
        }
        if kind::is_tuple(bits) {
            return Err(FormatError::unsupported(F, format!("tuple member '{}' (type bits {bits:#x})", m.name)));
        }
        Ok(match bits {
            kind::BYTE => Raw::Done(Value::Int(self.byte()? as i64)),
            kind::INT => Raw::Done(Value::Int(self.packed()? as i64)),
            kind::REAL => Raw::Done(Value::Real(self.f32()?)),
            kind::STRING => Raw::Done(Value::String(self.string()?)),
            kind::OBJECT => Raw::Ref(self.packed()?),
            kind::STRUCT => {
                let target = self.find_class(m.class_name.as_deref().unwrap_or(""))?;
                let tm = self.classes[target].members.clone();
                let exists = self.bit_field(tm.len())?;
                let id = self.new_object(target)?;
                for (i, member) in tm.iter().enumerate() {
                    if !exists[i] {
                        continue;
                    }
                    if kind::is_tuple(member.bits) {
                        return Err(FormatError::unsupported(F, format!("tuple struct member '{}'", member.name)));
                    }
                    let v = self.read_value(member)?;
                    self.raw_fields[id][i] = Some(v);
                }
                Raw::Struct(id)
            }
            kind::VEC4 | kind::VEC8 | kind::VEC12 | kind::VEC16 => Raw::Done(Value::Vec(self.floats(kind::vec_size(bits).unwrap())?)),
            _ => return Err(self.err(format!("unimplemented member type {bits:#x} ('{}')", m.name))),
        })
    }

    fn read_array_at_depth(&mut self, m: &Member, len: usize) -> Result<Vec<Raw>> {
        let base = kind::base(m.bits);
        let mut out = Vec::with_capacity(len.min(1 << 20));
        match base {
            kind::STRING => {
                for _ in 0..len {
                    out.push(Raw::Done(Value::String(self.string()?)));
                }
            }
            kind::STRUCT => {
                let target = self.find_class(m.class_name.as_deref().unwrap_or(""))?;
                let tm = self.classes[target].members.clone();
                let exists = self.bit_field(tm.len())?;
                let ids: Vec<ObjId> = (0..len).map(|_| self.new_object(target)).collect::<Result<_>>()?;
                for (j, member) in tm.iter().enumerate() {
                    if !exists[j] {
                        continue;
                    }
                    if kind::is_tuple(member.bits) {
                        return Err(FormatError::unsupported(F, format!("tuple struct member '{}'", member.name)));
                    }
                    let column = self.read_array(member, len)?;
                    for (id, v) in ids.iter().zip(column) {
                        self.raw_fields[*id][j] = Some(v);
                    }
                }
                out.extend(ids.into_iter().map(Raw::Struct));
            }
            kind::OBJECT => {
                for _ in 0..len {
                    out.push(Raw::Ref(self.packed()?));
                }
            }
            kind::BYTE => {
                for &b in self.bytes(len)? {
                    out.push(Raw::Done(Value::Int(b as i64)));
                }
            }
            kind::INT => {
                if self.version >= 3 {
                    self.packed()?; // element type, unused
                }
                for _ in 0..len {
                    out.push(Raw::Done(Value::Int(self.packed()? as i64)));
                }
            }
            kind::REAL => {
                for _ in 0..len {
                    out.push(Raw::Done(Value::Real(self.f32()?)));
                }
            }
            kind::VEC4 | kind::VEC8 | kind::VEC12 | kind::VEC16 => {
                let n = kind::vec_size(base).unwrap();
                for _ in 0..len {
                    out.push(Raw::Done(Value::Vec(self.floats(n)?)));
                }
            }
            _ => return Err(self.err(format!("unimplemented array of type {:#x} ('{}')", m.bits, m.name))),
        }
        Ok(out)
    }

    fn resolve(&self, r: Raw) -> Result<Value> {
        Ok(match r {
            Raw::Done(v) => v,
            Raw::Struct(id) => Value::Object(Some(id)),
            Raw::Ref(i) => {
                let k = usize::try_from(i).ok().filter(|&k| k < self.remembered.len()).ok_or_else(|| FormatError::invalid(F, format!("object reference {i} out of range")))?;
                Value::Object(self.remembered[k])
            }
            Raw::Array(items) => Value::Array(items.into_iter().map(|x| self.resolve(x)).collect::<Result<_>>()?),
        })
    }
}

/// Default of a member that is not stored: empty array, zero vector, 0, null reference. Reals and strings have none.
fn default_value(bits: u32) -> Option<Value> {
    if kind::is_array(bits) || kind::is_tuple(bits) {
        return Some(Value::Array(Vec::new()));
    }
    if let Some(n) = kind::vec_size(bits) {
        return Some(Value::Vec(vec![0.0; n]));
    }
    match kind::base(bits) {
        kind::EMPTY | kind::BYTE | kind::INT => Some(Value::Int(0)),
        kind::OBJECT => Some(Value::Object(None)),
        _ => None,
    }
}

impl Tagfile {
    /// Reads a whole tagfile.
    pub fn read(d: &[u8]) -> Result<Self> {
        let mut r = Reader {
            d,
            pos: 0,
            depth: 0,
            slots: 0,
            version: 0,
            strings: vec!["string".into(), String::new()],
            classes: vec![Class { name: "object".into(), version: 0, parent: 0, own_members: Vec::new(), members: Vec::new() }],
            remembered: Vec::new(),
            objects: Vec::new(),
            raw_fields: Vec::new(),
        };
        let s1 = r.u32()?;
        let s2 = r.u32()?;
        if s1 != SIGNATURE_1 || s2 != SIGNATURE_2 {
            return Err(FormatError::invalid(F, format!("bad Havok magic {s1:08X} {s2:08X} (expected CAB00D1E D011FACE)")));
        }
        loop {
            let tag = r.packed()?;
            match tag {
                TAG_FILE_INFO => {
                    r.version = r.packed()?;
                    if r.version != 3 {
                        return Err(FormatError::unsupported(F, format!("tagfile version {}", r.version)));
                    }
                    r.remembered.push(None);
                }
                TAG_TYPE => {
                    let c = r.read_type()?;
                    r.classes.push(c);
                }
                TAG_OBJECT_REMEMBER => {
                    let id = r.read_object()?;
                    r.remembered.push(Some(id));
                }
                TAG_FILE_END => break,
                _ => return Err(r.err(format!("unhandled tag {tag}"))),
            }
        }
        let root = r.remembered.get(1).copied().flatten().ok_or_else(|| FormatError::invalid(F, "no root object"))?;
        let raw = std::mem::take(&mut r.raw_fields);
        for (id, fields) in raw.into_iter().enumerate() {
            for (i, f) in fields.into_iter().enumerate() {
                if let Some(v) = f {
                    let v = r.resolve(v)?;
                    r.objects[id].fields[i] = Some(v);
                }
            }
        }
        Ok(Tagfile { version: r.version, classes: r.classes, objects: r.objects, root })
    }

    pub fn class_of(&self, obj: ObjId) -> &Class {
        &self.classes[self.objects[obj].class]
    }

    /// The value of a member, or an error naming the class and member.
    pub fn get(&self, obj: ObjId, member: &str) -> Result<&Value> {
        let c = self.class_of(obj);
        let i = c.members.iter().position(|m| m.name == member).ok_or_else(|| FormatError::invalid(F, format!("{} has no member '{member}'", c.name)))?;
        self.objects[obj].fields[i].as_ref().ok_or_else(|| FormatError::invalid(F, format!("{}.{member} was not stored in the file", c.name)))
    }
    pub fn int(&self, obj: ObjId, member: &str) -> Result<i64> {
        match self.get(obj, member)? {
            Value::Int(v) => Ok(*v),
            v => Err(type_err(self, obj, member, "an integer", v)),
        }
    }
    pub fn real(&self, obj: ObjId, member: &str) -> Result<f32> {
        match self.get(obj, member)? {
            Value::Real(v) => Ok(*v),
            v => Err(type_err(self, obj, member, "a real", v)),
        }
    }
    pub fn string(&self, obj: ObjId, member: &str) -> Result<&str> {
        match self.get(obj, member)? {
            Value::String(v) => Ok(v),
            v => Err(type_err(self, obj, member, "a string", v)),
        }
    }
    /// An object member; `Ok(None)` for a null reference.
    pub fn object(&self, obj: ObjId, member: &str) -> Result<Option<ObjId>> {
        match self.get(obj, member)? {
            Value::Object(v) => Ok(*v),
            v => Err(type_err(self, obj, member, "an object", v)),
        }
    }
    pub fn array(&self, obj: ObjId, member: &str) -> Result<&[Value]> {
        match self.get(obj, member)? {
            Value::Array(v) => Ok(v),
            v => Err(type_err(self, obj, member, "an array", v)),
        }
    }
    /// An array of integers (byte or packed int arrays).
    pub fn ints(&self, obj: ObjId, member: &str) -> Result<Vec<i64>> {
        self.array(obj, member)?
            .iter()
            .map(|v| match v {
                Value::Int(i) => Ok(*i),
                v => Err(type_err(self, obj, member, "integer items", v)),
            })
            .collect()
    }
    /// An array of objects (`None` items are null references).
    pub fn objects_of(&self, obj: ObjId, member: &str) -> Result<Vec<Option<ObjId>>> {
        self.array(obj, member)?
            .iter()
            .map(|v| match v {
                Value::Object(o) => Ok(*o),
                v => Err(type_err(self, obj, member, "object items", v)),
            })
            .collect()
    }

    /// Every object reachable from `start` (breadth first, each once, `start` first).
    pub fn reachable(&self, start: ObjId) -> Vec<ObjId> {
        let mut seen = vec![false; self.objects.len()];
        let mut out = vec![start];
        seen[start] = true;
        let mut i = 0;
        while i < out.len() {
            let cur = out[i];
            i += 1;
            for f in self.objects[cur].fields.iter().flatten() {
                let mut push = |o: &Option<ObjId>| {
                    if let Some(o) = *o {
                        if !seen[o] {
                            seen[o] = true;
                            out.push(o);
                        }
                    }
                };
                match f {
                    Value::Object(o) => push(o),
                    Value::Array(items) => {
                        for it in items {
                            if let Value::Object(o) = it {
                                push(o);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// The variant of class `class_name`: the root's `namedVariants` entry whose `className` matches, else the first
    /// object of that class reachable from the root (breadth first).
    pub fn find_variant(&self, class_name: &str) -> Result<ObjId> {
        let root = self.root;
        if self.class_of(root).members.iter().any(|m| m.name == "namedVariants") {
            for v in self.objects_of(root, "namedVariants")?.into_iter().flatten() {
                if self.string(v, "className")? == class_name {
                    if let Some(o) = self.object(v, "variant")? {
                        return Ok(o);
                    }
                }
            }
        }
        self.reachable(root)
            .into_iter()
            .find(|&o| self.class_of(o).name == class_name)
            .ok_or_else(|| FormatError::invalid(F, format!("no '{class_name}' object in this file")))
    }
}

fn type_err(t: &Tagfile, obj: ObjId, member: &str, want: &str, got: &Value) -> FormatError {
    let got = match got {
        Value::Int(_) => "integer",
        Value::Real(_) => "real",
        Value::String(_) => "string",
        Value::Vec(_) => "vector",
        Value::Object(_) => "object",
        Value::Array(_) => "array",
    };
    FormatError::invalid(F, format!("{}.{member} is {got}, expected {want}", t.class_of(obj).name))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Encodes a packed int the way the reader decodes it.
    pub fn packed(v: i32) -> Vec<u8> {
        let neg = v < 0;
        let mut m = v.unsigned_abs();
        let mut first = (((m & 0x3f) as u8) << 1) | neg as u8;
        m >>= 6;
        let mut out = Vec::new();
        if m != 0 {
            first |= 0x80;
        }
        out.push(first);
        while m != 0 {
            let mut b = (m & 0x7f) as u8;
            m >>= 7;
            if m != 0 {
                b |= 0x80;
            }
            out.push(b);
        }
        out
    }
    pub fn string(s: &str) -> Vec<u8> {
        let mut o = packed(s.len() as i32);
        o.extend_from_slice(s.as_bytes());
        o
    }

    #[test]
    fn packed_ints_round_trip() {
        for v in [0, 1, -1, 31, 63, 64, -64, 1000, -1000, 123_456, 1 << 20] {
            let b = packed(v);
            let mut r = Reader { d: &b, pos: 0, depth: 0, slots: 0, version: 3, strings: vec![], classes: vec![], remembered: vec![], objects: vec![], raw_fields: vec![] };
            assert_eq!(r.packed().unwrap(), v, "{v}");
            assert_eq!(r.pos, b.len());
        }
    }

    fn header() -> Vec<u8> {
        let mut d = Vec::new();
        d.extend(SIGNATURE_1.to_le_bytes());
        d.extend(SIGNATURE_2.to_le_bytes());
        d.extend(packed(TAG_FILE_INFO));
        d.extend(packed(3));
        d
    }

    /// A class that names itself as the type of a struct member: every level of the recursion costs the file one byte.
    #[test]
    fn a_struct_that_contains_itself_is_refused_not_followed_to_the_end_of_the_file() {
        let mut d = header();
        // class S { s: struct S } -- the class list is [object, S]; the member names class "S" by its own name (string 1 is "")
        d.extend(packed(TAG_TYPE));
        d.extend(string("S"));
        d.extend(packed(0));
        d.extend(packed(0));
        d.extend(packed(1));
        d.extend(string("s"));
        d.extend(packed(kind::STRUCT as i32));
        d.extend(packed(-2)); // "S" (strings: string, "", S, s)
        d.extend(packed(TAG_OBJECT_REMEMBER));
        d.extend(packed(1));
        d.extend(std::iter::repeat(1u8).take(2_000_000)); // member present at every level
        d.extend(packed(TAG_FILE_END));
        let e = Tagfile::read(&d).unwrap_err().to_string();
        assert!(e.contains("nested") || e.contains("not stored") || e.contains("unknown"), "{e}");
    }

    /// An array of structs stores nothing per element when no member is present: the length alone must not be believed.
    #[test]
    fn a_huge_struct_array_is_refused() {
        let mut d = header();
        d.extend(packed(TAG_TYPE));
        d.extend(string("B"));
        d.extend(packed(0));
        d.extend(packed(0));
        d.extend(packed(1));
        d.extend(string("x"));
        d.extend(packed(kind::INT as i32));
        d.extend(packed(TAG_TYPE));
        d.extend(string("Root"));
        d.extend(packed(0));
        d.extend(packed(0));
        d.extend(packed(1));
        d.extend(string("items"));
        d.extend(packed((kind::STRUCT | kind::ARRAY) as i32));
        d.extend(packed(-2)); // "B" (strings: string, "", B, x, Root, items)
        d.extend(packed(TAG_OBJECT_REMEMBER));
        d.extend(packed(2));
        d.push(1);
        d.extend(packed(2_000_000));
        d.push(0); // no member of B stored
        d.extend(vec![0u8; 400_000]); // the length passes the "fits in the file" slack (8 per byte)
        d.extend(packed(TAG_FILE_END));
        let e = Tagfile::read(&d).unwrap_err().to_string();
        assert!(e.contains("objects"), "{e}");
    }

    #[test]
    fn thousands_of_classes_and_members_are_refused() {
        let mut d = header();
        for i in 0..2000 {
            d.extend(packed(TAG_TYPE));
            d.extend(string(&format!("C{i}")));
            d.extend(packed(0));
            d.extend(packed(0));
            d.extend(packed(0));
        }
        assert!(Tagfile::read(&d).unwrap_err().to_string().contains("classes"));
        let mut d = header();
        d.extend(packed(TAG_TYPE));
        d.extend(string("Wide"));
        d.extend(packed(0));
        d.extend(packed(0));
        d.extend(packed(100_000));
        assert!(Tagfile::read(&d).unwrap_err().to_string().contains("members"));
    }

    #[test]
    fn synthetic_file() {
        // type A { n: int, xs: array<real>, s: string, v: vec4 }; type Root { a: object<A>, items: array<struct B> }
        // type B { x: int, name: string }
        let mut d = Vec::new();
        d.extend(SIGNATURE_1.to_le_bytes());
        d.extend(SIGNATURE_2.to_le_bytes());
        d.extend(packed(TAG_FILE_INFO));
        d.extend(packed(3));
        // class 1: A
        d.extend(packed(TAG_TYPE));
        d.extend(string("A"));
        d.extend(packed(0));
        d.extend(packed(0));
        d.extend(packed(4));
        d.extend(string("n"));
        d.extend(packed(kind::INT as i32));
        d.extend(string("xs"));
        d.extend(packed((kind::REAL | kind::ARRAY) as i32));
        d.extend(string("s"));
        d.extend(packed(kind::STRING as i32));
        d.extend(string("v"));
        d.extend(packed(kind::VEC4 as i32));
        // class 2: B
        d.extend(packed(TAG_TYPE));
        d.extend(string("B"));
        d.extend(packed(0));
        d.extend(packed(0));
        d.extend(packed(2));
        d.extend(string("x"));
        d.extend(packed(kind::INT as i32));
        d.extend(string("name"));
        d.extend(packed(kind::STRING as i32));
        // class 3: Root
        d.extend(packed(TAG_TYPE));
        d.extend(string("Root"));
        d.extend(packed(0));
        d.extend(packed(0));
        d.extend(packed(2));
        d.extend(string("a"));
        d.extend(packed(kind::OBJECT as i32));
        d.extend(packed(-2)); // class name "A" (strings: string, "", A, n, xs, s, v, B, x, name, Root, a, items)
        d.extend(string("items"));
        d.extend(packed((kind::STRUCT | kind::ARRAY) as i32));
        d.extend(packed(-7)); // "B"
        // object 1: Root (a -> remembered 2), items = [B{x:5,name:"p"}, B{x:-3,name:"q"}]
        d.extend(packed(TAG_OBJECT_REMEMBER));
        d.extend(packed(3));
        d.push(0b11);
        d.extend(packed(2));
        d.extend(packed(2));
        d.push(0b11);
        d.extend(packed(5)); // element type
        d.extend(packed(5));
        d.extend(packed(-3));
        d.extend(string("p"));
        d.extend(string("q"));
        // object 2: A (n absent, xs = [1.5], s = "hi", v absent)
        d.extend(packed(TAG_OBJECT_REMEMBER));
        d.extend(packed(1));
        d.push(0b0110);
        d.extend(packed(1));
        d.extend(1.5f32.to_le_bytes());
        d.extend(string("hi"));
        d.extend(packed(TAG_FILE_END));

        let t = Tagfile::read(&d).unwrap();
        let root = t.root;
        assert_eq!(t.class_of(root).name, "Root");
        let a = t.object(root, "a").unwrap().unwrap();
        assert_eq!(t.class_of(a).name, "A");
        assert_eq!(t.int(a, "n").unwrap(), 0);
        assert_eq!(t.get(a, "xs").unwrap(), &Value::Array(vec![Value::Real(1.5)]));
        assert_eq!(t.string(a, "s").unwrap(), "hi");
        assert_eq!(t.get(a, "v").unwrap(), &Value::Vec(vec![0.0; 4]));
        let items = t.objects_of(root, "items").unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(t.int(items[0].unwrap(), "x").unwrap(), 5);
        assert_eq!(t.int(items[1].unwrap(), "x").unwrap(), -3);
        assert_eq!(t.string(items[1].unwrap(), "name").unwrap(), "q");
        assert_eq!(t.find_variant("B").unwrap(), items[0].unwrap());
        assert!(t.find_variant("Nope").is_err());
    }

    #[test]
    fn bad_magic_and_version() {
        assert!(Tagfile::read(&[0; 8]).is_err());
        let mut d = Vec::new();
        d.extend(SIGNATURE_1.to_le_bytes());
        d.extend(SIGNATURE_2.to_le_bytes());
        d.extend(packed(TAG_FILE_INFO));
        d.extend(packed(2));
        assert!(matches!(Tagfile::read(&d), Err(FormatError::Unsupported { .. })));
    }
}
