//! The session relay built into the binary comes from `XIVSIM_DEFAULT_SERVER` (`option_env!` in `game/net.rs`):
//! cargo must rebuild the crate when that variable changes.
//!
//! The public fight packs (`<id>-public.xpk`: logic only, no game file, under 1 MiB each) are embedded in the program
//! (`game/embedded.rs`, docs/tech/embedded-packs.md). They are not committed (`dist/` is ignored): they are taken from
//! `XIVSIM_EMBED_DIR` when set, else from `dist/` of the repository, and copied to `OUT_DIR`. A pack that is not there is
//! embedded as an empty file, which means "none": the program then behaves as before for that fight.
use std::path::PathBuf;

const IDS: [&str; 2] = ["tea", "dsr"];

fn embed_icon(out: &std::path::Path) {
    use std::process::Command;
    println!("cargo:rerun-if-changed=xivsim.ico");
    let target = std::env::var("TARGET").unwrap();
    let rc = out.join("xivsim.rc");
    std::fs::write(&rc, "1 ICON \"xivsim.ico\"\r\n").unwrap();
    let resource = if target.ends_with("-msvc") {
        let res = out.join("xivsim.res");
        // Cargo launched outside a Developer Prompt may not have the Windows SDK on PATH.
        #[cfg(windows)]
        let compiler = find_msvc_tools::find_tool(&target, "cl.exe")
            .and_then(|tool| tool.env().into_iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
                .and_then(|(_, paths)| std::env::split_paths(paths).map(|p| p.join("rc.exe")).find(|p| p.is_file())))
            .unwrap_or_else(|| PathBuf::from("rc.exe"));
        #[cfg(not(windows))]
        let compiler = "llvm-rc";
        let status = Command::new(compiler).args(["/nologo", "/fo"]).arg(&res).arg(rc).status().expect("Windows SDK resource compiler");
        assert!(status.success(), "failed to compile xivsim.ico");
        res
    } else {
        let obj = out.join("xivsim-icon.o");
        let status = Command::new("windres").arg(rc).arg(&obj).status().expect("windres");
        assert!(status.success(), "failed to compile xivsim.ico");
        obj
    };
    println!("cargo:rustc-link-arg-bin=xivsim={}", resource.display());
}

fn main() {
    println!("cargo:rerun-if-env-changed=XIVSIM_DEFAULT_SERVER");
    println!("cargo:rerun-if-env-changed=XIVSIM_EMBED_DIR");
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    // The browser already downloads the entire module compressed.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("wasm32") {
        for name in ["NotoSansJP-VF.ttf", "NotoSansSymbols2-Regular.ttf"] {
            let path = PathBuf::from("assets/fonts").join(name);
            println!("cargo:rerun-if-changed={}", path.display());
            let bytes = std::fs::read(path).expect("read interface font");
            let compressed = miniz_oxide::deflate::compress_to_vec(&bytes, 8);
            std::fs::write(out.join(format!("{name}.deflate")), compressed).expect("embed interface font");
        }
    }
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_icon(&out);
    }
    let src = std::env::var("XIVSIM_EMBED_DIR").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir")).join("../../dist"));
    for id in IDS {
        let from = src.join(format!("{id}-public.xpk"));
        println!("cargo:rerun-if-changed={}", from.display());
        let bytes = std::fs::read(&from).unwrap_or_default();
        std::fs::write(out.join(format!("embedded_{id}.xpk")), bytes).expect("write the embedded pack");
    }
}
