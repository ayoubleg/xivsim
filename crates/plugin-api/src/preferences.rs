use egui::{Context, Id};
use std::sync::Arc;
#[derive(Clone, Copy)]
pub struct WindowStyle {
    pub opacity: u8,
    pub close_on_escape: bool,
    pub lock: bool,
}
pub fn current(ctx: &Context) -> WindowStyle {
    ctx.data(|d| d.get_temp::<WindowStyle>(Id::new("plugin-style")))
        .unwrap_or(WindowStyle {
            opacity: 93,
            close_on_escape: true,
            lock: false,
        })
}
pub fn request(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(Id::new("preferences-open"), true));
}
#[derive(Default)]
pub struct Chrome {
    pub lang: String,
    pub title: String,
    pub close: String,
    pub collapse: String,
}

pub fn chrome(ctx: &Context) -> Arc<Chrome> {
    ctx.data(|d| d.get_temp::<Arc<Chrome>>(Id::new("plugin-chrome")))
        .unwrap_or_default()
}
