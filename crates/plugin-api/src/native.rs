use super::*;
use libloading::Library;
use std::{
    any::TypeId,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

// Only this small probe uses C ABI. Never exchange Rust objects between
// separately versioned SDKs, targets, compiler versions or feature graphs.
pub fn signature() -> u64 {
    let mut h = DefaultHasher::new();
    (
        "xivsim-plugin-v1",
        env!("XIVSIM_SDK_BUILD"),
        cfg!(debug_assertions),
        cfg!(panic = "abort"),
        TypeId::of::<Descriptor>(),
        TypeId::of::<egui::Context>(),
        TypeId::of::<WorldView>(),
        TypeId::of::<Pack>(),
        TypeId::of::<Value>(),
        std::mem::size_of::<Draw>(),
    )
        .hash(&mut h);
    h.finish()
}

#[macro_export]
macro_rules! export_plugin {
    ($entry:path) => {
        #[no_mangle]
        pub extern "C" fn xivsim_sdk_v1() -> u64 {
            $crate::native::signature()
        }
        #[no_mangle]
        pub fn xivsim_create_v1(services: $crate::Services) -> $crate::Descriptor {
            let _ = $crate::SERVICES.set(services);
            $entry()
        }
    };
}

pub fn discover(base: &Path) -> Vec<PathBuf> {
    let suffix = format!(".xivplugin{}", std::env::consts::DLL_SUFFIX);
    let mut paths = Vec::new();
    for dir in [
        base.to_path_buf(),
        base.join("plugins"),
        base.join("plugin"),
    ] {
        let start = paths.len();
        if let Ok(files) = dir.read_dir() {
            for file in files.flatten() {
                if file.file_type().is_ok_and(|t| t.is_file())
                    && file
                        .file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .ends_with(&suffix)
                {
                    paths.push(file.path());
                }
            }
        }
        paths[start..].sort();
    }
    paths
}

/// # Safety
/// Installed modules are trusted native code, with access to the whole process.
/// They must be built with this exact SDK. Keep the module mapped for the
/// lifetime of the process because egui retains callbacks after closing a panel.
pub unsafe fn load(path: &Path, services: Services) -> Result<Descriptor, String> {
    if !path.is_absolute() {
        return Err("expected absolute plugin path".into());
    }
    let lib = unsafe { Library::new(path) }.map_err(|e| e.to_string())?;
    let probe = unsafe { lib.get::<extern "C" fn() -> u64>(b"xivsim_sdk_v1") }
        .map_err(|e| e.to_string())?;
    if probe() != signature() {
        return Err("incompatible plugin build".into());
    }
    let entry = *unsafe { lib.get::<fn(Services) -> Descriptor>(b"xivsim_create_v1") }
        .map_err(|e| e.to_string())?;
    std::mem::forget(lib);
    Ok(entry(services))
}
