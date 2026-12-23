//! Worker-only bridge to the selected local game installation. Each worker owns its own
//! Wasm instance. Reopening drops the old index and read-ahead caches.

use std::cell::RefCell;
use std::sync::Arc;

use super::actors::chara::GameDir;
use wasm_bindgen::prelude::*;
use xivsim_extract::sqpack::ReadError;

thread_local! {
    static GAME: RefCell<Option<Arc<GameDir>>> = const { RefCell::new(None) };
    static CREATOR: RefCell<Option<Arc<GameDir>>> = const { RefCell::new(None) };
}

pub fn game() -> Result<Arc<GameDir>, String> {
    GAME.with(|g| g.borrow().clone())
        .ok_or_else(|| "No local game folder is open in this worker".to_string())
}

#[wasm_bindgen]
pub fn web_sq_open() -> Result<(), JsValue> {
    let dir = GameDir::open("").map_err(|e| JsValue::from_str(&e))?;
    GAME.with(|g| *g.borrow_mut() = Some(dir));
    CREATOR.with_borrow_mut(|c| *c = None);
    Ok(())
}

// Ordinary reads already use readLocal's overlay and fallback in the page.
// The synchronous creator needs the same lookup order inside its own worker.
#[wasm_bindgen]
pub fn web_creator_benchmark(enabled: bool) {
    CREATOR.with_borrow_mut(|c| *c = enabled.then(|| GameDir::web_archives(true)));
}

pub fn creator_game() -> Result<Arc<GameDir>, String> {
    CREATOR.with_borrow(Clone::clone).map_or_else(game, Ok)
}

#[wasm_bindgen]
pub fn web_sq_read(path: &str) -> Result<Option<Vec<u8>>, JsValue> {
    let dir = game().map_err(|e| JsValue::from_str(&e))?;
    match dir.read_game(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(ReadError::NotFound) => Ok(None),
        Err(e) => Err(JsValue::from_str(&format!("{path}: {e}"))),
    }
}
