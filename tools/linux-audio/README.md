# Linux sound build from Windows

The Linux binary plays sound through rodio -> cpal -> ALSA, which links `libasound`. To build it here without installing anything:

```powershell
powershell -File tools/linux-audio/setup.ps1     # once: target-linux-audio/libasound.so (empty stub for the linker only; needs zig)
. tools/linux-audio/env.ps1                       # in the shell that runs cargo: PKG_CONFIG -> pkg-config.cmd of this folder
cargo zigbuild --release -p xivsim-app --target x86_64-unknown-linux-gnu.2.31 --target-dir target-linux
```

For a plain check: `cargo check -p xivsim-app --target x86_64-unknown-linux-gnu --target-dir target-t2` after the same two steps
(`env.ps1` also points the C build scripts at zig). The stub is never shipped: the program loads the machine's real `libasound.so.2`.
macOS needs nothing here: CoreAudio comes with rodio, and `tools/build-macos.sh` runs on a Mac.
