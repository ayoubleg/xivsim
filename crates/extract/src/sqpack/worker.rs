//! Synchronous range reads in the dedicated worker. No browser handles enter the shared
//! SqPack state. The worker owns the selected Files and exposes only relative paths.

use super::{inv, ReadError};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = globalThis, js_name = xivHasFile)]
    fn has(path: &str) -> Result<bool, JsValue>;

    #[wasm_bindgen(catch, js_namespace = globalThis, js_name = xivReadFile)]
    fn bytes(path: &str, offset: f64, len: usize) -> Result<js_sys::Uint8Array, JsValue>;
}

fn io(path: &Path, error: JsValue) -> ReadError {
    ReadError::Io(format!("{}: {error:?}", path.display()))
}

pub(super) fn has_file(path: &Path) -> Result<bool, ReadError> {
    has(&path.to_string_lossy()).map_err(|e| io(path, e))
}

/// Length zero requests the complete index, never a data container.
pub(super) fn read(path: &Path, offset: u64, len: usize) -> Result<Vec<u8>, ReadError> {
    // All dat offsets are derived from a 32-bit index word times eight and are exact JS numbers.
    bytes(&path.to_string_lossy(), offset as f64, len)
        .map(|b| b.to_vec())
        .map_err(|e| io(path, e))
}

pub(super) struct File {
    path: PathBuf,
    window: Mutex<super::ReadWindow>,
}

impl File {
    pub(super) fn open(path: &Path) -> Result<Self, ReadError> {
        if !has_file(path)? {
            return Err(inv(format!("missing data file {}", path.display())));
        }
        Ok(Self {
            path: path.into(),
            window: Mutex::default(),
        })
    }
}

pub(super) fn read_at(file: &File, off: u64, len: usize) -> Result<Vec<u8>, ReadError> {
    let mut window = file.window.lock().unwrap_or_else(|e| e.into_inner());
    window.read(off, len, |n| read(&file.path, off, n))
}
