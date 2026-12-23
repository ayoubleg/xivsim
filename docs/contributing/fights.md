# Add a fight one playable phase at a time

Start with a short, verifiable sequence. A useful first PR includes a named phase, one tell, one resolving mechanic, a bot solution and a deterministic test.

## Create the pack

Copy [packs/_template](../../packs/_template) to an unused, lowercase directory such as `packs/practice`. First verify the destination is absent. Replace the sample identifier `tpl` throughout the copy, including `tpl-` locale keys and `tpl_` choice IDs. The folder and `[pack].id` must match. The template itself deliberately fails that check.

1. In `pack.toml`, set the ID, version, base, strategy list and phase order. Set the supported engine API and minimum version from features you actually use. Replace placeholder IDs only with verified values. Record where phase time zero falls in a pull.
2. Define arena dimensions and boundaries. Use `phases/p1/timeline.toml` for start points, exercises and scheduled events, the boss script for orchestration and mechanic scripts for the rules. Declare choices in `choices.toml`. Keep role positions and decisions under `strats/`. See the [pack schema](../design/03-pack-format.md) and [Rhai API](../design/02-sim-script-rhai-api.md).
3. Add name and UI keys to the pack locales. Test role swaps, the edge of each hit area and a deliberate failure. Check the first and last tick of a mechanic and the next start. Use a simple bot plan until these checks pass.
4. For visual work, mark cast start, tell, snapshot, impact and effect end independently. Check actor visibility, targetability, orientation, arena changes, persistent effects and cleanup between phases. Compare normal progression, direct start, pause and rewind. Record measured values and estimates separately.
5. Keep references local. Commit logic, indexes and reproducible tests. Do not commit proprietary assets, extracted models, private replays or local paths.

## Exercise the copied template

```sh
cargo run --locked -p xivsim-cli -- list packs/practice
cargo run --locked -p xivsim-cli -- run packs/practice --phase p1 --mech cleave --strat default --seed 0
cargo run --locked -p xivsim-cli -- test packs/practice
cargo run --locked -p xivsim-cli -- check packs/practice --quick --game-dir "/path/to/your/game"
```

Substitute your actual ID and mechanic. The final check uses the folder containing `sqpack`. Once the fight is playable, check discovery in the native UI and web pack index. Identify any changes needed in the [site build](https://github.com/ayoubleg/xivsim-site) and embedded pack list in [build.rs](../../crates/app/build.rs). Link the companion work in your [PR](../../CONTRIBUTING.md).

**Assistant brief** — Inventory the supplied timings and missing evidence, scaffold one phase in an unused directory, and implement one exercise with an alternate assignment. Report the first and last verified timestamps, test output and remaining approximations.
