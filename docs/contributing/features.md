# Change a feature across the project

Start from an observable problem. For example, a player who already has a converted appearance should be able to join without making anyone upload the same texture again.

| Change | Entry points | Regression to cover |
| --- | --- | --- |
| Rules, scheduling or scripting | [sim-core](../../crates/sim-core), [sim-script](../../crates/sim-script), [pack](../../crates/pack) | Same seed and choices produce the same result on replay. |
| UI and character editing | [app UI](../../crates/app/src/ui), [creator](../../crates/app/src/ui/creator), [locales](../../crates/app/locales) | Save and reopen a look, change one setting, cancel, then reopen. Check all supported locales. |
| Models, animation or effects | [xivformats](../../crates/xivformats), [anim](../../crates/anim), [xvfx](../../crates/xvfx), [render](../../crates/render) | Compare startup, effect lifetime, pause, rewind and cleanup on desktop and WebGPU. |
| Multiplayer | [session](../../crates/session), [skinshare](../../crates/skinshare), [local relay](../../server), [hosted relay](https://github.com/ayoubleg/xivsim-server) | Exercise host, two guests, reconnect, late join and missing data. |
| Strategy viewer or analyzer | [xivsim-site](https://github.com/ayoubleg/xivsim-site) | Add an anonymized fixture, check role assignments and links back to practice. |
| Extraction or developer utilities | [xivsim-extract](https://github.com/ayoubleg/xivsim-extract), [xivsim-tools](https://github.com/ayoubleg/xivsim-tools) | Use a temporary output folder. Test missing inputs and an existing destination. |

## Build the smallest regression

1. Write down the existing and expected states, then reproduce with the smallest local example. Add a focused test that fails for the same reason.
2. Follow the [session protocol](../design/04-session-protocol.md) and [translation conventions](../design/06-i18n.md) when relevant. Consider an older client, saved settings and a missing optional resource. Keep tests local and use synthetic fixtures.
3. For appearance transfers, test a cache hit, then a single missing file. The first case should send metadata only. In the second, the missing hash should trigger the transfer and other files should stay untouched.
4. Run checks for the crates you changed. Use the equivalent commands for sibling repositories from their own READMEs.

```sh
cargo test --locked -p xivsim-session
cargo test --locked -p xivsim-cli -- --test-threads=1
cargo check --locked -p xivsim-app
```

With the Rust WebAssembly target installed, check shared app changes with `cargo check --locked -p xivsim-app --target wasm32-unknown-unknown`. Describe any platform you could not test. File a [PR](../../CONTRIBUTING.md) per affected repository and cross-link them with compatibility and merge order.

**Assistant brief** — Trace one user action through the owning modules, propose a regression test, then implement the smallest compatible change. Report measured results, platform coverage and linked PRs.
