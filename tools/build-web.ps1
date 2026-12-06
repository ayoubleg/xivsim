# Builds the browser version into web\pkg (wasm + JS glue), see docs/tech/web.md.
# Usage:  tools\build-web.ps1 [-Profile wasm-release|dev] [-Manifests]
#   -Manifests also regenerates packs\*\manifest.json (needed once, and after any pack change).
#   -Manifests also writes packs/*/game/files.json (tools/game-files.py: the game files of each layer, read by the page).
#   Always: wasm-opt -Oz when `wasm-opt` (binaryen) is on the PATH, then web\pkg\xivsim_bg.wasm.gz (pre-compressed).
# Needs: rustup target wasm32-unknown-unknown, wasm-bindgen CLI == the wasm-bindgen version of Cargo.lock.
param([string]$Profile = 'wasm-release', [switch]$Manifests)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. "$PSScriptRoot\env.ps1"   # .env -> process environment (XIVSIM_DEFAULT_SERVER is read by rustc, see .env.example)
$env:CARGO_TARGET_DIR = Join-Path $root 'target-web'
cargo build --manifest-path "$root\crates\app\Cargo.toml" --profile $Profile --target wasm32-unknown-unknown
if ($LASTEXITCODE) { throw 'cargo build failed' }
$dir = if ($Profile -eq 'dev') { 'debug' } else { $Profile }
$wasm = Join-Path $env:CARGO_TARGET_DIR "wasm32-unknown-unknown\$dir\xivsim.wasm"
wasm-bindgen --out-dir "$root\web\pkg" --out-name xivsim --target web --no-typescript --remove-name-section --remove-producers-section $wasm
if ($LASTEXITCODE) { throw 'wasm-bindgen failed (version must match Cargo.lock)' }
$wasmOut = Join-Path $root 'web\pkg\xivsim_bg.wasm'
if (Get-Command wasm-opt -ErrorAction SilentlyContinue) {
    # -Oz kept after measuring -O3 / -O2 (docs/tech/perf.md, "Mémoire et code wasm"): same frame time (22 ms, P2), same load time, but
    # 44.6 / 45.1 MB instead of 37.4 MB (gzip 16.6 instead of 16.4 MB) and a wasm-opt run of 8 / 4 min instead of 5.5.
    # --all-features also lets it rewrite the imports in the compact form no browser reads yet ("Invalid import kind 126")
    wasm-opt -Oz --all-features --disable-compact-imports -o "$wasmOut.opt" $wasmOut
    if ($LASTEXITCODE -eq 0) { Move-Item -Force "$wasmOut.opt" $wasmOut } else { Write-Warning 'wasm-opt failed, wasm kept as is' }
} else {
    Write-Warning 'wasm-opt not found (binaryen, not installed by this script): the wasm is not optimised further'
}
# pre-compressed copy, served by tools\serve-web.py when the client accepts gzip
python -c "import gzip,shutil,sys; i=open(sys.argv[1],'rb'); o=gzip.GzipFile(sys.argv[1]+'.gz','wb',9,mtime=0); shutil.copyfileobj(i,o); o.close()" $wasmOut
if ($Manifests) {
    python "$root\tools\game-files.py"
    cargo run --manifest-path "$root\Cargo.toml" -p xivsim-cli -- pack manifest "$root\packs\common"
    cargo run --manifest-path "$root\Cargo.toml" -p xivsim-cli -- pack manifest "$root\packs\tea"
    cargo run --manifest-path "$root\Cargo.toml" -p xivsim-cli -- pack manifest "$root\packs\dsr"
    cargo run --manifest-path "$root\Cargo.toml" -p xivsim-cli -- pack index "$root\packs"
}
$f = Get-Item "$root\web\pkg\xivsim_bg.wasm"
"{0}: {1:N0} bytes" -f $f.Name, $f.Length
