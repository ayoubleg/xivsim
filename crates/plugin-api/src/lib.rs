//! Native plugin API. Build modules and the simulator together, with the same
//! rustc, target, features and allocator. This is a trusted native code boundary.
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
pub mod plugin_ui;
pub mod preferences;
pub mod shape;

pub use egui;
use serde_json::Value;
use xivsim_pack::{i18n::Localizer, Pack};
use xivsim_sim_core::{view::WorldView, RunDefs, Slot, StampedEvent};

pub struct Static<'a> {
    pub pack: &'a Pack,
    pub defs: &'a RunDefs,
    pub loc: &'a Localizer,
    pub lang: &'a str,
    pub seat_jobs: Jobs,
    pub marks: [Option<[f32; 2]>; 8],
}
pub struct Jobs(pub [Option<u32>; 8]);
impl Jobs {
    pub fn get(&self, slot: Slot) -> Option<u32> {
        self.0[slot.index()]
    }
}
pub struct Shown<'a> {
    pub view: Option<&'a WorldView>,
    pub viewer: Slot,
    pub party: [Slot; 8],
    pub seat: Option<Slot>,
    pub seat_nicks: &'a [Option<String>; 8],
    pub run_id: Option<u32>,
    pub seek_epoch: u32,
    pub events: &'a [StampedEvent],
    pub tick: f64,
    pub now: f64,
}
pub struct Output {
    pub signs: [u8; 8],
    pub shapes: Vec<shape::Shape>,
}
pub struct Draw<'a> {
    pub ctx: &'a egui::Context,
    pub textures: plugin_ui::Textures<'a>,
    pub project: &'a dyn Fn([f32; 3]) -> Option<[f32; 2]>,
    pub hidden: bool,
    pub open: bool,
    pub toggle: bool,
}
#[derive(Clone, Copy)]
pub struct Services {
    pub open_url: fn(&str) -> bool,
    pub clipboard: fn() -> Option<String>,
    pub copy: fn(&str) -> bool,
}
pub static SERVICES: std::sync::OnceLock<Services> = std::sync::OnceLock::new();
pub fn open_external(url: &str) -> bool {
    (SERVICES.get().unwrap().open_url)(url)
}
pub fn clipboard_text() -> Option<String> {
    (SERVICES.get().unwrap().clipboard)()
}
pub fn set_clipboard_text(s: &str) -> bool {
    (SERVICES.get().unwrap().copy)(s)
}

pub trait Plugin: Send + Sync {
    fn settings(&mut self, _value: &Value) {}
    fn reset(&mut self) {}
    fn update(&mut self, st: &Static, shown: &Shown, out: &mut Output);
    fn draw(&mut self, st: &Static, shown: &Shown, draw: &mut Draw) -> Option<Value>;
}
pub struct Descriptor {
    pub id: &'static str,
    pub name: &'static str,
    pub shortcut: Option<u8>,
    pub overlay: bool,
    pub menu_labels: &'static [(&'static str, &'static str)],
    pub create: fn(&[String]) -> Box<dyn Plugin>,
}

pub struct LocalPartySigns;
impl LocalPartySigns {
    /// One-based sign indices in the game's marking controller.
    pub fn icon(sign: u8) -> Option<u32> {
        let n = u32::from(sign);
        Some(match sign {
            1..=5 => 61200 + n,
            6..=8 => 61210 + n - 5,
            9..=10 => 61220 + n - 8,
            11..=14 => 61230 + n - 10,
            15..=17 => 61206 + n - 15,
            _ => return None,
        })
    }
}
