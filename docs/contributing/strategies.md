# Add a strategy without changing the fight

A strategy decides where players go and what bots do. A different spread should still face the same targeting, damage, timing and failure rules.

1. Name the variant, phase and source. Record the role mapping, north reference, waymarks, units and any swaps. Mark unresolved positions. Compare [LPDU's tables](../../packs/tea/strats/lpdu/strat.toml) and [P2 bot code](../../packs/tea/strats/lpdu/bots/p2.rhai).
2. Add `packs/<fight>/strats/<key>/strat.toml`. Register the key in the pack's `strats` array. Preserve `default_strat` for an alternative. Add the label in the pack locales. Use the [NAUR skeleton](../../packs/tea/strats/naur/strat.toml) as an inheritance example.
3. Set `base = "lpdu"` only where inheritance is intentional. Declare supported phases and credit the source. Override the smallest set of points, role tables, lists, steps or bot functions. Use the existing phase coordinate frame. Account for all eight seats, including swaps and mirrored patterns.
4. Treat G006 as a list of expected keys that still come from the base. G007 lists resolved contributions. Document inherited work. An inherited skeleton is incomplete coverage.
5. Add a test with the new strategy and another with the original on the same choices. Compare the relevant movement and the combat outcome. Run the entire phase as well as the mechanic so late positions do not break the next assignment.

```sh
cargo run --locked -p xivsim-cli -- run packs/tea --phase p2 --mech limit_cut --strat lpdu --seed 0
cargo run --locked -p xivsim-cli -- run packs/tea --phase p2 --mech limit_cut --strat naur --seed 0
```

Replace `naur` with the new key when testing your variant. Inspect the human role and bot seats in the UI. For a guide, submit a linked PR to [xivsim-site](https://github.com/ayoubleg/xivsim-site/tree/main/public/js/strats) with the diagrams, role instructions and strategy source. List remaining inherited mechanics in your [PR](../../CONTRIBUTING.md).

**Assistant brief** — Compare the supplied guide with the base strategy for one mechanic. Produce a role-by-role table of intentional changes and inherited positions. Implement only sourced overrides and show the before and after runs with identical choices.
