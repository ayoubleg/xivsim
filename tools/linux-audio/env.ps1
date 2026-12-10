# Dot-source it before a Linux cargo command in the same PowerShell session:  . tools/linux-audio/env.ps1
# Points the `alsa-sys` build script at the stand-in pkg-config of this folder (target-linux-audio/ must exist: setup.ps1).
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$env:PKG_CONFIG = Join-Path $here 'pkg-config.cmd'
$env:PKG_CONFIG_ALLOW_CROSS = '1'
# Only for a plain `cargo check --target x86_64-unknown-linux-gnu` (cargo zigbuild sets its own C compiler for builds): the C
# build scripts (ring, ...) get zig as compiler.
$env:CRATE_CC_NO_DEFAULTS = '1'
$env:CC_x86_64_unknown_linux_gnu = 'zig cc -target x86_64-linux-gnu.2.31'
$env:CXX_x86_64_unknown_linux_gnu = 'zig c++ -target x86_64-linux-gnu.2.31'
$env:AR_x86_64_unknown_linux_gnu = 'zig ar'
