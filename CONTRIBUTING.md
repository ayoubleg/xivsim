# Contributing to XIVSim

You can contribute a single corrected position, another regional strategy, a deterministic test, a fight or a feature. Small pull requests are easier to replay and review.

## Choose a starting point

- [Scenarios](docs/contributing/scenarios.md) covers reproducible assignments, timeline starts and assertions.
- [Strategies](docs/contributing/strategies.md) covers bot movement and placements for a different solution.
- [Fights](docs/contributing/fights.md) starts a new pack and validates its first phase.
- [Features](docs/contributing/features.md) maps engine, session, UI, rendering and companion changes to tests.

## From a fork to a pull request

New to Git, or prefer to work without a terminal? Follow the [Git guide](https://github.com/ayoubleg/xivsim/wiki/Git-Guide). The short version is below.

Fork the repository that owns the change. Clone your fork, then branch from the current upstream `main`. Replace `YOUR_ACCOUNT` and the example branch with your own.

```sh
git clone https://github.com/YOUR_ACCOUNT/xivsim.git
cd xivsim
git remote add upstream https://github.com/ayoubleg/xivsim.git
git fetch upstream main
git switch -c strat/dsr-shining-blade upstream/main
cargo run --locked -p xivsim-cli -- test packs/dsr p1_shining_blade
```

Reproduce the starting behaviour, make one change and run the relevant checks. Add only the intended files. For an edit to the existing example test, the final steps might look like this.

```sh
git status --short
git add packs/dsr/tests/p1_shining_blade_west_ccw.toml
git diff --cached --check
git diff --cached
git commit -m "Cover the west counter-clockwise Shining Blade assignment"
git push -u origin HEAD
gh pr create --repo ayoubleg/xivsim --base main --web
```

You can also [open a PR on GitHub](https://github.com/ayoubleg/xivsim/compare). Use the [review template](.github/pull_request_template.md). Link related PRs in other repositories and explain which should merge first. A maintainer handles release tags, binary builds and deployment.

## Checks and evidence

- Record the exact command, role, phase, strategy, seed and forced choices. Include a short expected versus observed result. For timing corrections, give the phase clock origin, event and timestamp with a source you may share.
- Headless runs and DSR's Shining Blade tests work from a clean checkout. Full pack validation checks indexed game assets even with `--no-run`. For that check, provide your local game folder via `--game-dir`. Report missing assets or unavailable oracle journals separately from behavioural failures.
- For existing locales, update English, French, German and Japanese together. Before submitting changed combat data, update the affected pack version and check whether minimum engine support changed.
- Share minimal, anonymized evidence. Keep game data, personal character exports, private logs, FF Logs credentials, local configuration and compiled files out of commits, issues and PR attachments. Respect source licences and credit contributors.

The project is licensed under [GPL-3.0-only](LICENSE). See [NOTICE.md](NOTICE.md) for third-party credits.
