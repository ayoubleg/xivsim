use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
};

// Cargo's package version can remain unchanged when a shared struct changes.
// Include the sources that define the Rust types exchanged across the boundary.
fn fingerprint(dir: &Path, hash: &mut DefaultHasher) {
    let mut paths: Vec<_> = dir.read_dir().unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            fingerprint(&path, hash);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            path.hash(hash);
            std::fs::read(path).unwrap().hash(hash);
        }
    }
}

fn main() {
    let compiler = std::process::Command::new(std::env::var_os("RUSTC").unwrap())
        .arg("-vV")
        .output()
        .unwrap();
    assert!(compiler.status.success());
    let mut hash = DefaultHasher::new();
    compiler.stdout.hash(&mut hash);
    for dir in ["src", "../sim-core/src", "../pack/src"] {
        println!("cargo:rerun-if-changed={dir}");
        fingerprint(Path::new(dir), &mut hash);
    }
    println!("cargo:rustc-env=XIVSIM_SDK_BUILD={}", hash.finish());
    println!("cargo:rerun-if-changed=build.rs");
}
