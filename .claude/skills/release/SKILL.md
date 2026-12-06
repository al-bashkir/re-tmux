---
name: release
description: Release a new version of retmux. Summarize the changes in CHANGELOG.md, set the version, commit, tag vX.Y.Z on main and push; the release workflow then builds the archives and publishes the GitHub release. Use when the user asks to release, cut or publish a version.
---

# Release retmux

A tag `vX.Y.Z` on `main` starts `.github/workflows/release.yml`. The workflow:

1. checks that the tag is on `main`, that `Cargo.toml` has version X.Y.Z, and that
   `CHANGELOG.md` has a section `## X.Y.Z` (`tools/release-notes.sh`);
2. builds `retmux` for x86_64 Linux, aarch64 Linux and aarch64 macOS;
3. publishes the release with the archives, `SHA256SUMS` and the section as the notes.

## Steps

1. **Start state.** The branch is `main`, the tree is clean, and after `git fetch origin`
   `main` is equal to `origin/main`. The last `build` and `Coverage` runs on this commit
   passed (`gh run list --branch main --limit 4`). If not, stop and tell the user why.
2. **Changes.** Find the last tag: `git describe --tags --abbrev=0`. With no tag, the
   last release is 0.0.3, commit `b18c83eb`. Read `git log --format='%h %s' LAST..main`
   and the `## main` section of `CHANGELOG.md`.
3. **Version.** retmux is before 1.0. A new feature, or a change that breaks configs or
   scripts, gives the next minor version (0.1.0 to 0.2.0). Only fixes give the next patch
   version (0.1.0 to 0.1.1). Tell the user the version and one line of reason, and wait
   for the user to agree.
4. **CHANGELOG.md.** Rename `## main` to `## X.Y.Z - YYYY-MM-DD` (today) and put a new
   empty `## main` above it. In the section:
   - write one short line for each change that a user can see; many commits that make
     one change are one line;
   - start each line with a verb: Add, Change, Fix, Remove, Rename;
   - write no commit hashes, PR numbers, batch or task numbers; write refactors, tests,
     CI and docs only when a user sees the result;
   - keep the lines that are already in `## main` and add what is missing from the log;
     not more than about 15 lines.

   Show the section to the user.
5. **Version in the files.** Set `version` in `Cargo.toml`. `cargo build` updates
   `Cargo.lock` (build as `AGENTS.md` says).
6. **Checks.** `sh tools/release-notes.sh vX.Y.Z` prints the section. `cargo test`,
   `cargo clippy --all-targets -- -Dwarnings` and
   `git ls-files '*.rs' | xargs rustfmt --check --edition 2024` pass.
7. **Commit on main.** Stage `CHANGELOG.md Cargo.toml Cargo.lock` by name. The
   subject is `build(release): X.Y.Z`, the body is Why / What / Proof as `AGENTS.md`
   says. Do not make the tag yet.
8. **Tag and push.** Ask the user first, in a paragraph of its own: "Push the release
   commit to main and the tag vX.Y.Z to origin?". After a yes, make the annotated tag
   and push in one command:
   `git tag -a vX.Y.Z -m "retmux X.Y.Z" && git push --atomic origin main vX.Y.Z`.
   With `fetch.prunetags` (it can be set in `~/.gitconfig`), a fetch deletes a tag that
   is only local, and an editor can start a fetch at any time: a tag made earlier can be
   gone at the push.
9. **Watch.** Find the run: `gh run list --workflow release.yml --limit 1`. Wait for it:
   `gh run watch <id> --exit-status`. Give the user the release URL:
   `gh release view vX.Y.Z --json url --jq .url`.

## When the release run fails

- **No release was published** (the check or a build failed): read the log
  (`gh run view <id> --log-failed`) and fix the cause on `main`. Ask the user before you
  move the tag: `git push --delete origin vX.Y.Z`, `git tag -d vX.Y.Z`, then tag the
  fixed commit and push the tag again.
- **The release was published:** do not move or delete the tag. Fix on `main` and make
  the next patch release.
