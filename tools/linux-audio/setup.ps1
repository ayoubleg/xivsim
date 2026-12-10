# Link-time stand-in for libasound, so the Linux binary (rodio -> cpal -> ALSA) builds from this Windows machine without any
# system install: no ALSA package, no sysroot, nothing outside the repository. See tools/linux-audio/README.md.
#
#   powershell -File tools/linux-audio/setup.ps1           # writes target-linux-audio/ (ignored by git)
#   . tools/linux-audio/env.ps1                             # sets PKG_CONFIG* for the current PowerShell session
#
# What it makes in target-linux-audio/: libasound.so (a stub: every `snd_*` function the `alsa-sys` crate declares, empty, soname
# libasound.so.2; it is only read by the linker, it is never shipped) and libasound.so.2 (same file, for linkers that look for the soname).
# The real libasound.so.2 of the user's machine is what the program loads at start.
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$out = Join-Path $root 'target-linux-audio'
New-Item -ItemType Directory -Force $out | Out-Null

$gen = Get-ChildItem (Join-Path $env:USERPROFILE '.cargo\registry\src\*\alsa-sys-0.4.*\src\generated.rs') | Select-Object -First 1
if (-not $gen) { throw 'alsa-sys sources not found: run `cargo fetch` first.' }
$names = Select-String -Path $gen.FullName -Pattern 'pub fn (snd_[a-z0-9_]+)' | ForEach-Object { $_.Matches[0].Groups[1].Value } | Sort-Object -Unique
$c = ($names | ForEach-Object { "void $_(void) {}" }) -join "`n"
$cfile = Join-Path $out 'libasound-stub.c'
Set-Content -Path $cfile -Value $c -Encoding ascii

$zig = (Get-Command zig.exe -ErrorAction SilentlyContinue).Source
if (-not $zig) { throw 'zig.exe not found (winget install zig.zig).' }
& $zig cc -target x86_64-linux-gnu -shared -nostdlib '-Wl,-soname,libasound.so.2' -o (Join-Path $out 'libasound.so') $cfile
if ($LASTEXITCODE -ne 0) { throw 'zig cc failed' }
Copy-Item (Join-Path $out 'libasound.so') (Join-Path $out 'libasound.so.2') -Force
Write-Host "stub written: $out ($($names.Count) functions)"
