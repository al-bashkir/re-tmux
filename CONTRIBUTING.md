# Contributing to retmux

retmux uses Git Flow.

- `develop` is the default branch. Make your branch from `develop` (for example
  `feature/NAME`) and open the pull request against `develop`.
- `main` has only released code. Only a `release/X.Y.Z` or a `hotfix/X.Y.Z` branch
  merges into `main`: the check `source-branch` stops other pull requests into `main`.
- A pull request merges with a merge commit, not a squash or a rebase. It needs the
  checks `fmt`, `clippy` and `build`.
- A release: a `release/X.Y.Z` branch from `develop` gets the version and the
  `CHANGELOG.md` section. It merges into `main`, the merge gets the tag `vX.Y.Z`, and
  then `main` merges back into `develop`. A hotfix does the same with a
  `hotfix/X.Y.Z` branch made from `main`.
- The rules for code, tests and commit messages are in `AGENTS.md`.
