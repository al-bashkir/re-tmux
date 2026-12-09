---
name: release
description: Release a new version of retmux with Git Flow. Make release/X.Y.Z from develop, summarize the changes in CHANGELOG.md, set the version, merge the branch into main by a pull request, tag vX.Y.Z and merge main back into develop; the release workflow then builds the archives and publishes the GitHub release. Use when the user asks to release, cut or publish a version.
---

# Release retmux

retmux uses Git Flow (`CONTRIBUTING.md`). A release goes from `develop` to `main` through a
branch `release/X.Y.Z`. The rulesets of `main` and `develop` stop a direct push: each merge is
a pull request with a merge commit and needs the checks `fmt`, `clippy (ubuntu-latest)` and
`build (ubuntu-latest)`, and `source-branch` for `main`.

A tag `vX.Y.Z` on `main` starts `.github/workflows/release.yml`. The workflow:

1. checks that the tag is on `main`, that `Cargo.toml` has version X.Y.Z, and that
   `CHANGELOG.md` has a section `## X.Y.Z` (`tools/release-notes.sh`);
2. builds `retmux` for x86_64 Linux, aarch64 Linux and aarch64 macOS;
3. publishes the release with the archives, `SHA256SUMS` and the section as the notes.

## Steps

1. **Start state.** The tree is clean. After `git fetch origin`, the last `build` run on
   `develop` passed (`gh run list --branch develop --workflow build.yml --limit 1`). If not,
   stop and tell the user why.
2. **Changes.** Find the last tag: `git describe --tags --abbrev=0 origin/develop`. With no
   tag, the last release is 0.0.3, commit `b18c83eb`. Read
   `git log --no-merges --format='%h %s' LAST..origin/develop` and the `## main` section of
   `CHANGELOG.md`.
3. **Version.** retmux is before 1.0. A new feature, or a change that breaks configs or
   scripts, gives the next minor version (0.1.0 to 0.2.0). Only fixes give the next patch
   version (0.1.0 to 0.1.1). Tell the user the version and one line of reason, and wait
   for the user to agree.
4. **Release branch.** `git switch -c release/X.Y.Z origin/develop`.
5. **CHANGELOG.md.** Rename `## main` to `## X.Y.Z - YYYY-MM-DD` (today) and put a new
   empty `## main` above it. In the section:
   - write one short line for each change that a user can see; many commits that make
     one change are one line;
   - start each line with a verb: Add, Change, Fix, Remove, Rename;
   - write no commit hashes, PR numbers, batch or task numbers; write refactors, tests,
     CI and docs only when a user sees the result;
   - keep the lines that are already in `## main` and add what is missing from the log;
     not more than about 15 lines.

   Show the section to the user.
6. **Version in the files.** Set `version` in `Cargo.toml`. `cargo build` updates
   `Cargo.lock` (build as `AGENTS.md` says).
7. **Checks.** `sh tools/release-notes.sh vX.Y.Z` prints the section. `cargo test`,
   `cargo clippy --all-targets -- -Dwarnings` and
   `git ls-files '*.rs' | xargs rustfmt --check --edition 2024` pass.
8. **Commit on the release branch.** Stage `CHANGELOG.md Cargo.toml Cargo.lock` by name.
   The subject is `build(release): X.Y.Z`, the body is Why / What / Proof as `AGENTS.md`
   says.
9. **Pull request into main.** Ask the user first, in a paragraph of its own: "Push
   release/X.Y.Z and open its pull request into main?". After a yes:
   `git push -u origin release/X.Y.Z && gh pr create --base main --head release/X.Y.Z --title "release: X.Y.Z" --body "Git Flow release X.Y.Z: the version and the CHANGELOG.md section."`.
   The push also runs `build` on every platform and `Coverage` (the regress suite). Wait
   for all checks: `gh pr checks release/X.Y.Z --watch`. If one fails, fix it on the
   release branch with its own commit, and ask the user before each push.
10. **Merge and tag.** Ask the user first, in a paragraph of its own: "Merge the release
    pull request into main, push the tag vX.Y.Z and merge main back into develop?". After
    a yes, merge with `gh pr merge release/X.Y.Z --merge`. Then make the annotated tag on
    the merge and push it in one command:
    `git fetch origin main && git diff --quiet release/X.Y.Z origin/main && git tag -a vX.Y.Z -m "retmux X.Y.Z" origin/main && git push origin vX.Y.Z`.
    The `git diff` stops the tag when `main` after the merge is not the release branch (for
    example, a hotfix that is not in `develop`). With `fetch.prunetags` (it can be set in
    `~/.gitconfig`), a fetch deletes a tag that is only local, and an editor can start a
    fetch at any time: a tag made earlier can be gone at the push.
11. **Merge main back into develop.** `develop` needs the release commit:
    `gh pr create --base develop --head main --title "Merge main into develop after X.Y.Z" --body "Git Flow: develop gets the release commit of X.Y.Z."`.
    Take the number N from the URL, then `gh pr checks N --watch` and
    `gh pr merge N --merge`. If the pull request has conflicts (a hotfix can conflict in
    `CHANGELOG.md`), make a branch from `origin/develop`, merge `origin/main` into it, fix
    the conflicts, and open the pull request from that branch.
12. **Watch.** Find the run: `gh run list --workflow release.yml --limit 1`. Wait for it:
    `gh run watch <id> --exit-status`. Give the user the release URL:
    `gh release view vX.Y.Z --json url --jq .url`.

## A hotfix

A fix that must go out before the rest of `develop`:

1. `git switch -c hotfix/X.Y.Z origin/main`, with the next patch version as X.Y.Z.
2. Make the fix as `AGENTS.md` says: the failing test first, then the fix, each change in
   its own commit.
3. Do steps 5 to 12 with `hotfix/X.Y.Z` in place of `release/X.Y.Z`. The changes for
   `CHANGELOG.md` are `git log --no-merges LAST..hotfix/X.Y.Z`.

## When the release run fails

- **No release was published** (the check or a build failed): read the log
  (`gh run view <id> --log-failed`). Ask the user before you delete the tag:
  `git push --delete origin vX.Y.Z && git tag -d vX.Y.Z`. Fix the cause in a branch
  `hotfix/X.Y.Z` (the same version) from `origin/main`, then do steps 9 to 12 with it.
- **The release was published:** do not move or delete the tag. Fix it with a hotfix and
  the next patch version.
