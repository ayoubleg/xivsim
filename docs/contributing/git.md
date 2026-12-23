# Git guide for contributors

You do not need to know Git to improve a strategy. Pick the path that fits you.

| You want to | Use |
| --- | --- |
| Fix a sentence, a position or one number | [The browser](#edit-one-file-in-the-browser) |
| Change several files without a terminal | [GitHub Desktop](#github-desktop) |
| Build, test and iterate | [The command line](#command-line) |

## Words you will meet

- **Repository**: the project folder with its full history. XIVSim has five, listed in the [project map](../../README.md#project-map). Work in the one that owns your change.
- **Fork**: your own copy of a repository on GitHub. You can push to it freely.
- **Branch**: a separate line of work. Use one branch per change.
- **Commit**: a saved step, with a message that says what changed.
- **Pull request (PR)**: your request to merge a branch into XIVSim. It is where the change is discussed and reviewed.

## Edit one file in the browser

1. Open the file on GitHub, for example a strategy under [packs/tea/strats](../../packs/tea/strats).
2. Select the pencil icon. GitHub offers to create a fork the first time. Accept.
3. Make the change, then select **Commit changes**. Describe the change in one line.
4. Select **Propose changes**, then **Create pull request**. Fill in the template.

A reviewer can run the tests for you. Say in the PR that you did not run them.

## GitHub Desktop

1. Install [GitHub Desktop](https://desktop.github.com/) and sign in.
2. On the repository page, select **Fork**. Then select **Code** → **Open with GitHub Desktop** and clone your fork. When asked how you plan to use it, choose **To contribute to the parent project**.
3. Select **Current branch** → **New branch**. Name it after the change, such as `strat/tea-wormhole-positions`. Base it on `upstream/main`.
4. Edit the files. The **Changes** tab shows every difference. Untick anything you did not mean to change.
5. Write a summary, select **Commit**, then **Publish branch**.
6. Select **Preview Pull Request**, check the diff, then **Create pull request**.

## Command line

Install [Git](https://git-scm.com/downloads). The [GitHub CLI](https://cli.github.com/) is optional and shortens a few steps. Replace `YOUR_ACCOUNT` with your GitHub name.

### Set up once

Fork the repository on GitHub, then:

```sh
git clone https://github.com/YOUR_ACCOUNT/xivsim.git
cd xivsim
git remote add upstream https://github.com/ayoubleg/xivsim.git
git remote -v
```

`origin` is your fork. `upstream` is XIVSim. To keep your email address out of public commits, enable **Keep my email addresses private** in your [GitHub email settings](https://github.com/settings/emails) and use the `noreply` address shown there:

```sh
git config user.name "Your name"
git config user.email "ID+YOUR_ACCOUNT@users.noreply.github.com"
```

### Start a change

```sh
git fetch upstream
git switch -c strat/tea-wormhole-positions upstream/main
```

Suggested prefixes: `strat/`, `scenario/`, `fight/`, `fix/`, `feature/`, `docs/`.

### Save your work

```sh
git status --short
git diff
git add packs/tea/strats
git diff --cached
git commit -m "Move the TEA Wormhole soak positions closer to the wall"
```

Name the files you add. `git add .` can pick up captures or local files. Write the message as what the commit does, with the fight and mechanic in it.

### Test, push and open the PR

```sh
cargo run --locked -p xivsim-cli -- run packs/tea --phase p2 --mech limit_cut --strat lpdu --seed 0
git push -u origin HEAD
gh pr create --repo ayoubleg/xivsim --base main --web
```

Replace the test with one that covers your change. Without the GitHub CLI, open the [compare page](https://github.com/ayoubleg/xivsim/compare) and choose **compare across forks**.

### Answer a review

Commit on the same branch and push again. The PR updates by itself.

```sh
git add packs/tea/strats
git commit -m "Keep the healer position used by the LPDU strategy"
git push
```

### Catch up with XIVSim

```sh
git fetch upstream
git merge upstream/main
git push
```

If Git reports a conflict, open each listed file and look for `<<<<<<<`. Keep the right lines, remove the three marker lines, then:

```sh
git add path/to/the/file
git commit
git push
```

To give up and return to where you were, run `git merge --abort`.

### Try someone else's pull request

With the GitHub CLI, replace `123` with the PR number. Read the changed files before you build them.

```sh
gh pr checkout 123
cargo run --locked --release -p xivsim-app
```

## When something goes wrong

| Situation | Command |
| --- | --- |
| See where you are | `git status` |
| Unstage a file and keep its changes | `git restore --staged path/to/file` |
| Fix the last commit message, before pushing | `git commit --amend` |
| Undo the last commit and keep the changes, before pushing | `git reset --soft HEAD~1` |
| Undo a commit that is already pushed | `git revert COMMIT` |
| Put unfinished work aside, then bring it back | `git stash`, then `git stash pop` |
| Discard the changes of one file **for good** | `git restore path/to/file` |
| I committed on `main` instead of a branch | `git switch -c my-change`, then push that branch |

If you committed a password, a token or a private log, removing it in a new commit is not enough. The old commit keeps it. Revoke the secret first, then tell a maintainer.

## Before you ask for a review

- One subject per pull request.
- `git diff upstream/main...HEAD` shows only what you meant to change.
- No game files, personal characters, private logs or build output.
- The [template](../../.github/pull_request_template.md) says what you tested, and what you could not test.

Next: [scenarios](scenarios.md) · [strategies](strategies.md) · [fights](fights.md) · [features](features.md)
