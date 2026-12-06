//! The session relay built into the binary comes from `XIVSIM_DEFAULT_SERVER` (`option_env!` in `game/net.rs`):
//! cargo must rebuild the crate when that variable changes.
fn main() {
    println!("cargo:rerun-if-env-changed=XIVSIM_DEFAULT_SERVER");
    println!("cargo:rerun-if-changed=build.rs");
}
