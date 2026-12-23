# Build a reproducible practice scenario

A scenario can be a fixed set of assignments in a pack test, or a new entry in the practice menu. Start with a test to make the desired outcome measurable.

## Reproduce Shining Blade

Compare [north clockwise](../../packs/dsr/tests/p1_shining_blade_north_cw.toml) with [west counter-clockwise](../../packs/dsr/tests/p1_shining_blade_west_ccw.toml). The boss direction and dash change while the party and strategy stay fixed.

```sh
cargo run --locked -p xivsim-cli -- choices packs/dsr --json
cargo run --locked -p xivsim-cli -- run packs/dsr --phase p1 --mech shining_blade --strat lpdu --seed 0 --choice p1_slash_first=0 --choice p1_adelphel_cardinal=3 --choice p1_adelphel_dash=1
cargo run --locked -p xivsim-cli -- test packs/dsr p1_shining_blade
```

The west case should end cleanly. The two existing tests should pass. To add a third case, check the value order in [choices.toml](../../packs/dsr/choices.toml). Create a uniquely named file under `packs/dsr/tests/`. Set `[run]` phase, mechanic, strat, pilots and choices. Use `focus` for the viewed role. Set `[expect]` from the intended outcome, including `clean`, `fail_count` and `dead`. Keep an oracle path only when the matching journal exists and reviewers can obtain it.

## Add a practice start

1. Inspect [P1's timeline](../../packs/dsr/phases/p1/timeline.toml). The start key `shining` at 50.7 seconds and mechanic key `shining_blade` have different purposes. A start continues through the phase. A mechanic ends at its declared boundary.
2. Give the new `[[start]]` a unique key, phase-relative time and localized label. For a bounded exercise, add a `[[mechanic]]` pointing to it, with an end time and only relevant choices. Add the choice definitions and translations before using them.
3. Check what happened before the start. Recreate active actors, debuffs, targets, arena state, pending events and bot positions through the pack's existing start logic. Compare the same instant in a continuous pull. Test retry, pause and seeking.
4. Run the new filtered test and the neighbouring cases. Compare two seeds, then force the same choices twice. Include an exact reproduction and expected failure or success in the [PR](../../CONTRIBUTING.md).

**Assistant brief** — Reproduce the supplied role and assignment from the closest passing test. Identify the first differing event. Add the smallest test and menu change needed, run both start paths, and report any unverified timing.
