//! Windows GUI startup. Keep normal diagnostics for terminals and test harnesses.
//! A desktop launch opens a bounded log next to the executable only on error.

use bevy::app::PluginGroupBuilder;
use bevy::log::{tracing_subscriber, Level, LogPlugin};
use std::fs::File;
use std::io::{self, IsTerminal, Write};
use std::sync::OnceLock;
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE,
    Storage::FileSystem::{GetFileType, FILE_TYPE_DISK, FILE_TYPE_PIPE},
    System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE},
};

static DESKTOP: OnceLock<()> = OnceLock::new();

pub fn init() {
    // Attaching can replace standard handles. Preserve pipes and files supplied by the caller.
    let redirected = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].into_iter().any(|id| {
        // SAFETY: query only the standard handles borrowed from this process, before starting threads.
        unsafe {
            let h = GetStdHandle(id);
            !h.is_null() && h != INVALID_HANDLE_VALUE && matches!(GetFileType(h), FILE_TYPE_DISK | FILE_TYPE_PIPE)
        }
    });
    if redirected || io::stderr().is_terminal() {
        return;
    }
    // SAFETY: this only joins an existing parent console. Explorer has none.
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0 {
        return;
    }
    let _ = DESKTOP.set(());
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = writeln!(writer(), "{info}");
        previous(info);
    }));
}

fn writer() -> Box<dyn Write> {
    static LOG: OnceLock<Option<File>> = OnceLock::new();
    let log = LOG.get_or_init(|| {
        let path = std::env::current_exe().ok()?.with_file_name("xivsim.log");
        if path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return None;
        }
        let mut file = File::create(path).ok()?;
        writeln!(file, "xivsim v{}", xivsim_pack::SIM_VERSION).ok()?;
        Some(file)
    });
    match log {
        Some(file) if file.metadata().is_ok_and(|m| m.len() < 1024 * 1024) => Box::new(file),
        _ => Box::new(io::sink()),
    }
}

pub fn startup_error(message: &str) {
    if DESKTOP.get().is_some() {
        let _ = writeln!(writer(), "xivsim: {message}");
    } else {
        eprintln!("xivsim: {message}");
    }
}

pub fn configure(plugins: PluginGroupBuilder) -> PluginGroupBuilder {
    if DESKTOP.get().is_none() {
        return plugins;
    }
    plugins.set(LogPlugin {
        level: Level::ERROR,
        filter: String::new(),
        fmt_layer: |_| Some(Box::new(tracing_subscriber::fmt::layer().with_ansi(false).with_writer(writer))),
        ..Default::default()
    })
}
