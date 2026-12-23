# xivsim

A simulator for FINAL FANTASY XIV raid fights, driven by packs. The engine (Rust, Bevy) is generic; each fight is a
**pack**: timelines, mechanics scripts (Rhai), tables, strategies and texts, laid over a shared base pack.

This repository holds the engine and the packs. It contains **no file from the game**: a public pack carries only logic
and file lists, and the files of your own installation are added next to it by the extractor
([xivsim-extract](https://github.com/ayoubleg/xivsim-extract)).

## Layout

- `crates/` : the simulation core (no rendering), the script layer, packs, the session protocol, readers for the game
  formats, VFX, the renderer, the Bevy app (`xivsim-app`) and the command line (`xivsim-cli`).
- `packs/common` : the base pack; `packs/<fight>` : one fight each.
- `server/` : the session relay for multiplayer.
- `web/` : the browser build.
- `docs/` holds design contracts and technical notes. Helper scripts, skinfit and reference tooling live in [xivsim-tools](https://github.com/ayoubleg/xivsim-tools).

## Build and run

Requires a recent stable Rust toolchain.

```sh
cargo build -p xivsim-app --release
cargo run -p xivsim-cli -- --help      # pack tooling: build, check, run headless
cargo test -p xivsim-cli -- --test-threads=1
```

Run the app from the repository root (it looks for `packs/` in the current folder). Local paths of external material are
read from a `.env` file (copy `.env.example`); everything is optional for a plain build.

Set `XIVSIM_UPDATE_SITE` at build time to enable native update checks against your site. The default download destination is GitHub Releases.
For the optional build scripts, link the tools checkout as described in its README. On a Mac, one script builds the release binaries for Apple Silicon and Intel into `dist/release/`
(`xivsim-macos-arm64`, `xivsim-macos-x86_64`):

```sh
xcode-select --install                               # once
brew install rustup && rustup default stable         # once (or https://rustup.rs)
sh tools/build-macos.sh
```

## Related repositories

- [xivsim-extract](https://github.com/ayoubleg/xivsim-extract) : reads your own game installation and completes a public pack.
- [xivsim-site](https://github.com/ayoubleg/xivsim-site) : the website (strategy viewer, log analysis, help pages).
- [xivsim-server](https://github.com/ayoubleg/xivsim-server) : Cloudflare Worker (relay, hosting) and a local Python server.

## Licence

GPL-3.0-only (`LICENSE`). What the project derives from, with each licence: `NOTICE.md`. Third-party licence texts: `licenses/`.

FINAL FANTASY is a registered trademark of Square Enix Holdings Co., Ltd. This project contains no file from the game and is
not affiliated with or endorsed by SQUARE ENIX.
