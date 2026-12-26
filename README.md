<div align="center">

# XIVSim

**Practice a raid mechanic solo. Bring your party. Review the pull.**

[Play in your browser](https://xivsim.raidslop.workers.dev/play/) · [Desktop downloads](https://xivsim.raidslop.workers.dev/download.html) · [Strategy guides](https://xivsim.raidslop.workers.dev/strats.html) · [Pull analyzer](https://xivsim.raidslop.workers.dev/analyze.html)

[Releases](https://github.com/ayoubleg/xivsim/releases/latest) · [Guide](https://github.com/ayoubleg/xivsim/wiki) · [Bonus: character creator](#bonus-character-creator) · [Contribute a strategy](docs/contributing/strategies.md) · [Build a fight](docs/contributing/fights.md) · [Contributor guide](CONTRIBUTING.md)

</div>

XIVSim is an independent **FINAL FANTASY XIV raid simulator** built with Rust and Bevy. Pick a role, start at a mechanic and play through it in 3D. A run can be as short as Limit Cut or as long as a full pull.

[![A late phase of Dragonsong's Reprise in XIVSim](docs/images/fight-dsr-late.webp)](https://github.com/ayoubleg/xivsim/wiki/Practice)

### Start with one mechanic

1. Open [Play](https://xivsim.raidslop.workers.dev/play/) in a WebGPU browser or launch the desktop build. Select your local game folder when prompted for visuals.
2. Choose **The Epic of Alexander** → **P2** → **Limit Cut**. Pick a seat and let the bots take the other positions. Repeat the same pattern or change the assignments.
3. For group practice, select **Host** under **Play together** and share the invitation link or code. Friends can join from the browser or desktop. The [public server](https://xivsim.raidslop.workers.dev/) is already configured. No server setup is required.
4. Walk through the mechanic in [Strategies](https://xivsim.raidslop.workers.dev/strats.html). Open a sample or a supported FF Logs pull in the [Analyzer](https://xivsim.raidslop.workers.dev/analyze.html) to review movement, timing and mistakes by role.

### What you can practice

| Encounter | Practice | Current strategy coverage |
| --- | --- | --- |
| [The Epic of Alexander (TEA)](packs/tea) | P1 through P4, including Limit Cut, Wormhole and Perfect Alexander | LPDU. The NAUR and JP variants inherit LPDU placements where their own data is missing. |
| [Dragonsong's Reprise (DSR)](packs/dsr) | P1 through P7, including the intermission and Rewind | LPDU. Alternate positions and bot plans are welcome. |

**Visual cues you can learn.** The renderer uses your local game files to bring arena layouts, character models, animations and visual effects (VFX) into the same timeline as combat. Practice reading a cast, a tether or a ground effect in context. Timing and visual fidelity vary by mechanic. Reproducible corrections are welcome.

**Multiplayer with less uploading.** For converted appearances, the client announces file names and hashes first. A transfer starts when another player is missing a file. Players who already have the files can reuse them.

### Bonus: character creator

Make your own character with the **8.0 customization options**, then play your pulls with it.

[![XIVSim character creator: a black mage with cyan and pink hair next to the settings panel](docs/images/creator-hero.webp)](https://github.com/ayoubleg/xivsim/wiki/Character-Creator)

- **8.0 options:** free RGB colours for skin, hair and each eye, plus three face paint layers. They are read from the official 8.0 benchmark. Without it, you get the options of your current game version.
- **Outfit:** every gear slot, two dyes per piece, glasses and weapons.
- **Import:** game saves, `.chara` files and Glamourer designs.

[See the creator guide](https://github.com/ayoubleg/xivsim/wiki/Character-Creator)

### Where the data comes from

The public release ships combat logic and file lists. Game assets come from your own installation. The app can read local game data directly. For a separate local copy, use [xivsim-extract](https://github.com/ayoubleg/xivsim-extract). Keep extracted assets and personal exports local.

### Project map

| Repository | Start here |
| --- | --- |
| **[xivsim](https://github.com/ayoubleg/xivsim)** | This repository. The simulator, combat packs, web player, session protocol and local relay. |
| [xivsim-site](https://github.com/ayoubleg/xivsim-site) | Website, strategy diagrams, mitigation sheets and FF Logs analysis. |
| [xivsim-server](https://github.com/ayoubleg/xivsim-server) | Hosted multiplayer relay, website delivery, session cache and local Python server. |
| [xivsim-extract](https://github.com/ayoubleg/xivsim-extract) | Desktop and command-line tools for completing public packs from your game files. |
| [xivsim-tools](https://github.com/ayoubleg/xivsim-tools) | Build scripts, pack authoring, appearance conversion and multiplayer test tools. |

Inside this repository, [packs/common](packs/common) supplies shared data. Each fight adds its own timelines, Rhai mechanics, strategies, choices, translations and tests. The [simulation core](crates/sim-core), [script layer](crates/sim-script) and [pack loader](crates/pack) can run without a GPU through the [CLI](crates/cli).

The [app](crates/app) connects [animation](crates/anim), [effects](crates/xvfx) and [rendering](crates/render) to a [session](crates/session). The [web player](web) uses WebAssembly. The [standalone relay](server) is available if you want to host your own sessions.

### Run from source

Use a current stable Rust toolchain. From the repository root, try a headless pull first.

```sh
cargo run --locked -p xivsim-cli -- run packs/tea --phase p2 --mech limit_cut --strat lpdu --seed 0
cargo run --locked -p xivsim-cli -- test packs/dsr p1_shining_blade
cargo run --locked --release -p xivsim-app
```

The desktop build uses [the public relay configuration](.cargo/config.toml). Set `XIVSIM_DEFAULT_SERVER` to override it, or use `--server ws://127.0.0.1:8787` with a local relay. The hosted web player connects to its own host. Additional build instructions are in [xivsim-tools](https://github.com/ayoubleg/xivsim-tools#scripts-that-run-from-the-simulator-checkout).

### Make practice better for your group

A pull request can start with one reproducible mistake or a different way to solve one mechanic. Pick a [scenario](docs/contributing/scenarios.md), [strategy](docs/contributing/strategies.md), [new encounter](docs/contributing/fights.md) or [feature](docs/contributing/features.md). New to Git? The [Git guide](https://github.com/ayoubleg/xivsim/wiki/Git-Guide) goes from a fork to a pull request, with or without a terminal. Read [CONTRIBUTING.md](CONTRIBUTING.md) for the branch, validation and review process. Coding assistants can start with [AGENTS.md](AGENTS.md).

### License and credits

[GPL-3.0-only](LICENSE) · [Credits and third-party notices](NOTICE.md) · [License texts](licenses)

FINAL FANTASY is a registered trademark of Square Enix Holdings Co., Ltd. XIVSim is a community project and is unaffiliated with Square Enix. No game files are distributed in this repository.
