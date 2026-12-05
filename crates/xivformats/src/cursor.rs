//! Sequential little-endian reader over a byte slice, for the table-shaped formats (MDL, MTRL, EID, IMC).
//! A short read is an [`FormatError::Invalid`] naming the format and the field.

use crate::{FormatError, Result};

pub(crate) struct Cursor<'a> {
    pub d: &'a [u8],
    pub pos: usize,
    pub format: &'static str,
}

impl<'a> Cursor<'a> {
    pub fn new(d: &'a [u8], format: &'static str) -> Self {
        Self { d, pos: 0, format }
    }
    pub fn at(d: &'a [u8], pos: usize, format: &'static str) -> Self {
        Self { d, pos, format }
    }
    fn short(&self, what: &str, n: usize) -> FormatError {
        FormatError::invalid(self.format, format!("file ends inside {what} (need {n} bytes at offset {}, size {})", self.pos, self.d.len()))
    }
    pub fn bytes(&mut self, n: usize, what: &str) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or_else(|| self.short(what, n))?;
        let s = self.d.get(self.pos..end).ok_or_else(|| self.short(what, n))?;
        self.pos = end;
        Ok(s)
    }
    pub fn u8(&mut self, what: &str) -> Result<u8> {
        Ok(self.bytes(1, what)?[0])
    }
    pub fn u16(&mut self, what: &str) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes(2, what)?.try_into().unwrap()))
    }
    pub fn u32(&mut self, what: &str) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(4, what)?.try_into().unwrap()))
    }
    pub fn f32(&mut self, what: &str) -> Result<f32> {
        Ok(f32::from_le_bytes(self.bytes(4, what)?.try_into().unwrap()))
    }
    pub fn u16s(&mut self, n: usize, what: &str) -> Result<Vec<u16>> {
        (0..n).map(|_| self.u16(what)).collect()
    }
    pub fn u32s(&mut self, n: usize, what: &str) -> Result<Vec<u32>> {
        (0..n).map(|_| self.u32(what)).collect()
    }
    pub fn f32s<const N: usize>(&mut self, what: &str) -> Result<[f32; N]> {
        let mut a = [0f32; N];
        for v in &mut a {
            *v = self.f32(what)?;
        }
        Ok(a)
    }
}

/// NUL-terminated string at `off` inside `buf` (UTF-8, lossy: the game's strings are ASCII). Out of range = "".
pub(crate) fn c_string(buf: &[u8], off: usize) -> String {
    let Some(s) = buf.get(off..) else { return String::new() };
    let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
    String::from_utf8_lossy(&s[..end]).into_owned()
}
