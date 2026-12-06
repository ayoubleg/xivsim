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

# .env at the root (KEY=VALUE lines): read line by line, never sourced; a variable already set wins. Only
# XIVSIM_DEFAULT_SERVER (the session relay built into the binary, see .env.example) matters to this script.
if [ -f .env ]; then
    while IFS= read -r line || [ -n "$line" ]; do
        case "$line" in
            XIVSIM_DEFAULT_SERVER=*)
                v=${line#XIVSIM_DEFAULT_SERVER=}
                v=$(printf '%s' "$v" | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' -e 's/^"\(.*\)"$/\1/' -e "s/^'\(.*\)'\$/\1/")
                if [ -n "$v" ] && [ -z "${XIVSIM_DEFAULT_SERVER:-}" ]; then XIVSIM_DEFAULT_SERVER=$v; export XIVSIM_DEFAULT_SERVER; fi
                ;;
        esac
    done < .env
fi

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
