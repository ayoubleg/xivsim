#!/bin/sh
# Release builds of the simulator for macOS, to run ON a Mac from the repository root:
#   sh tools/build-macos.sh
# Needs Apple's command line tools (xcode-select --install) and rustup (brew install rustup && rustup default stable, or
# https://rustup.rs). Builds Apple Silicon and Intel and writes both into dist/release/ under the names the site lists:
#   dist/release/xivsim-macos-arm64     dist/release/xivsim-macos-x86_64
# The binaries are not signed: a downloaded copy is blocked by macOS at first launch until the user allows it
# (right-click > Open, or: xattr -d com.apple.quarantine <file>).
set -eu
cd "$(dirname "$0")/.."

if ! command -v rustup >/dev/null 2>&1; then
    echo "rustup not found: brew install rustup && rustup default stable (then, if cargo is still missing:" >&2
    echo '  export PATH="$(brew --prefix rustup)/bin:$PATH")' >&2
    exit 1
fi
rustup target add aarch64-apple-darwin x86_64-apple-darwin

mkdir -p dist/release
for pair in aarch64-apple-darwin:arm64 x86_64-apple-darwin:x86_64; do
    target=${pair%%:*}
    name=xivsim-macos-${pair##*:}
    cargo build --release -p xivsim-app --target "$target"
    cp "target/$target/release/xivsim" "dist/release/$name"
    echo "built dist/release/$name"
done
ls -l dist/release
