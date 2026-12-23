# Working on XIVSim with a coding assistant

Read [CONTRIBUTING.md](CONTRIBUTING.md) and the guide for the requested change before editing. Work from the repository root. Inspect the nearest existing example and check the actual CLI help and Rust schema. Older notes may reference files outside this checkout.

| Request | Guide | First comparison |
| --- | --- | --- |
| Reproduce an assignment or add a practice start | [Scenarios](docs/contributing/scenarios.md) | [Shining Blade](packs/dsr/tests/p1_shining_blade_west_ccw.toml) |
| Teach bots a different solution | [Strategies](docs/contributing/strategies.md) | [TEA inheritance](packs/tea/strats/naur/strat.toml) |
| Implement an encounter | [Fights](docs/contributing/fights.md) | [Starter pack](packs/_template) |
| Change a shared capability, UI, renderer or protocol | [Features](docs/contributing/features.md) | [Design contracts](docs/design) |

1. Describe the affected fight, phase, role, start, seed and expected outcome, or the feature's user-visible acceptance criteria. Separate measured facts from estimates. If a necessary timing or placement is unknown, record the gap instead of guessing.
2. Run a small baseline. Keep combat rules in the encounter, bot decisions in the strategy and reusable behaviour in Rust. Avoid changing unrelated packs. Never weaken a test to fit an implementation.
3. Keep changes deterministic across direct starts, continuous pulls and clients. Use the existing choices and simulation clock. Keep all existing locale keys in sync. Preserve local settings and other contributors' edits.
4. Run the focused checks in the guide. Record exact commands, results, limitations and any missing local assets. Stop only processes you started, by PID, and remove temporary files you created.
5. Review the diff for private data, captures, game files, local paths and generated output. Follow the [PR template](.github/pull_request_template.md). Open a pull request from a topic branch when authorized. Never push directly to the upstream default branch, publish a release or deploy a service as part of a contribution.

**Handoff** — report changed files, the shortest reproduction, validation results, remaining uncertainty and the PR link or ready-to-use PR description.
