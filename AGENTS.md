# AGENTS.md

Rules for people and coding agents who change retmux.

## What this project is

retmux is a Rust implementation of tmux that started as a port of C tmux 3.8.
The reference for what retmux does is tmux 3.8: the source at tag `3.8` of
https://github.com/tmux/tmux and the `tmux` 3.8 binary. When retmux and tmux
3.8 do different things, retmux is wrong, unless the difference is on purpose
and is in the "Differences kept for now" list of
`docs/retmux-vs-tmux-report.html`.

tmux 3.8 is the reference for behaviour, not for the shape of the code. New
code is written the Rust way. Old code is rewritten the Rust way when a change
touches it (see "How to change code").

## Code layout

- `src/` follows the C files: `window.c` is `src/window_.rs`,
  `cmd-new-window.c` is `src/cmd_/cmd_new_window.rs`, `compat/imsg.c` is
  `src/compat/imsg.rs`. Code that has no C file gets its own file, for example
  `src/server_state.rs` (the object tables).
- Code that is not rewritten yet keeps the C names and shapes. Rewritten code
  uses Rust names (`Session`, `WindowPane`, `SessionId`). Names change when
  their code is rewritten, never in a rename sweep.
- `src/cmd_parse.lalrpop` is the command parser (C: `cmd-parse.y`).
- `regress/` has the shell test scripts (as in tmux, plus many new ones).
- `tools/` has the gate tools: `regress-suite.sh` (the whole regress suite in
  a clean environment) and `bench-output.sh` (server CPU time for output).
  `release-notes.sh` prints the `CHANGELOG.md` section of a release tag.
  `regress-limit.sh` runs one regress script with a time limit for
  `regress/Makefile` (the Coverage job): a script that hangs gets a snapshot of
  its processes in the log. `regress-limit-test.sh` checks it.
- `docs/retmux-vs-tmux-report.html` compares retmux with tmux 3.8.
- Branches follow Git Flow (`CONTRIBUTING.md`): pull requests go to `develop`,
  the default branch, and only `release/*` and `hotfix/*` merge into `main`.
  A pull request merges with a merge commit.
- Releases: the release skill (`.claude/skills/release/SKILL.md`) merges a
  `release/X.Y.Z` branch into `main`, tags `vX.Y.Z` there and merges `main` back
  into `develop`. `.github/workflows/release.yml` publishes the release.

## Build

- Rust 1.100 or later (`rust-version` in `Cargo.toml`).
- Needs libevent 2 (`libevent_core`) and a terminfo database.
- If only the versioned `libevent_core-2.1.so.7` is installed, add a link
  directory: see "From source" in `README.md`.
- `cargo build` must have 0 warnings. `cargo clippy --all-targets` must be
  clean.
- Every Rust file must be in rustfmt form:
  `git ls-files '*.rs' | xargs rustfmt --check --edition 2024`.
  `cargo fmt --check` is not enough: it does not see the modules declared
  inside the `cfg_pub_mods!` macro. `rustfmt.toml` has nightly-only options,
  but CI uses stable Rust only and checks with stable rustfmt, which skips
  them. Format with `nightly-2026-12-04` when you have it: the files are in
  that form, and stable rustfmt accepts it.

## Tests

- `cargo test` runs the unit tests.
- A regress script runs against the binary in `TEST_TMUX`:
  `cd regress && TEST_TMUX=$PWD/../target/debug/retmux sh NAME.sh`.
  Use the debug build: it stops on integer overflow, so it finds more bugs.
- Run the same script with `TEST_TMUX=/path/to/tmux-3.8` to see what C tmux
  does. A new script must pass on tmux 3.8, unless it tests a difference on
  purpose: then its first comment says `Fails on tmux 3.8 on purpose:` and
  why, on one line, so `grep` finds it.
- A script must pass whatever the login shell of the user is: tests also run
  with `SHELL=/bin/sh`. Wait for a state (a loop with a limit), not a time.
- Scripts use the sockets `-Ltest`, `-Ltest2` and so on (copies of tmux 3.8
  scripts keep their own names). `kill-server` returns before the server has
  exited: to start a server again on the same socket, use `stop_server $TMUX`
  from `regress-common.inc`. Run one script at a time, or give each run its
  own `TMUX_TMPDIR`. Never use the default socket, and never stop processes
  by name (`pkill`, `killall`): a tmux server of the user can run on the
  same machine.
- `sh tools/regress-suite.sh BIN` runs the whole regress suite against the
  binary `BIN`.

## How to change code

1. Keep what tmux 3.8 does. A change that loses a tmux function, or changes
   output (also whitespace, the order of list output, error text), is wrong.
   An improvement over tmux 3.8 (hardening, a C bug that retmux does not copy)
   is a separate commit, and it goes in the list of differences in the report.
2. Undefined behaviour of C is not copied: a C read out of bounds, a use after
   free or an overflow becomes a safe check with the same visible result. C
   `u_int` arithmetic that wraps on purpose uses `wrapping_*` in Rust.
3. Write the failing test first (a regress script or a unit test), see it fail
   for the expected reason, then make the smallest fix.
4. Rewrite what you touch. A function is touched when the change edits what it
   does. Rewrite it the Rust way together with its signature, in a `refactor`
   commit before the fix:
   - references or typed IDs (`SessionId`, `WindowId`, `PaneId`, `ClientId`)
     in place of raw pointers, `Option` in place of null;
   - `&[u8]` or `Vec<u8>` for tmux strings, owned types in place of
     `xstrdup` and `free`;
   - `Result<T, E>` in place of `-1` plus a `cause` out-parameter;
   - `enum` for states, iterators in place of `tailq` and `rb` loops.

   Callers that the change does not touch keep their code and call the new
   signature through a small adapter. A mechanical edit at a call site, made
   only to fit a rewritten API, is not a touch. A `refactor` commit changes no
   behaviour: `tools/regress-suite.sh` passes before and after it. If a
   rewrite cannot keep a C result (for example a C walk over the stale links
   of a removed node), the commit body says so and the report lists the
   difference.

   A change whose only aim is to remove `unsafe` is also a touch: it rewrites
   the functions it names in `refactor` commits, with the same rules, also
   when no other change edits them. Such a change keeps every result of
   tmux 3.8; if it cannot, it stops and asks the maintainer. In a series of
   such commits, each commit runs the regress scripts that reach its code and
   names them in `Proof:`, and the whole suite runs at the end of the series
   (at most about 10 commits); the last commit gives the suite result before
   and after the series.
5. Sessions, windows, panes and clients are in the tables of `ServerState`
   (`src/server_state.rs`). Rewritten code refers to them by ID and gets an
   object for a short scope (`with`, `with_mut`). Inside a scope, call no
   other server code: copy out the IDs and values you need first, then call
   on. Old code may reach the same object through a raw-pointer field
   (`wp.window`, `c.session`, and so on); no check sees that. Every build
   panics on a nested `with_mut`, on `with` during `with_mut`, and on `close`
   or `remove` of the table inside a scope; `find`, `get` and the `all_*`
   cursors are not checked. Libevent callbacks of rewritten code get an ID,
   not an object pointer, and look the object up when they run. `find` gives
   only live objects; a closed object (destroyed, but references remain) is
   for code that holds a reference. A loop uses an `all_*` cursor: its body
   may destroy objects. Only a hot loop whose body adds, closes and removes
   nothing in the table (as a plain `TAILQ_FOREACH` of C) may use
   `for_each_live`: one borrow for the whole walk, and a panic if the body
   changes the table.
6. New code is safe Rust. New `unsafe` is only for FFI (libc, libevent,
   terminfo) and for adapters and accessors between old and rewritten code.
   Each `unsafe` block gets a `// SAFETY:` comment. A file that has no
   `unsafe` left starts with `#![forbid(unsafe_code)]`, added in the commit
   that removes its last `unsafe`, so that `unsafe` cannot come back.
7. Bytes that are not valid UTF-8 are data: keep them (`&[u8]`, `CStr`), do not
   convert a C string to `String` on the way to storage or output.
8. A change in `grid_.rs`, `grid_view.rs`, `input.rs`, `screen_write.rs`,
   `tty_.rs`, `tty_draw.rs`, `format.rs`, `format_draw_.rs` or `utf8.rs` runs
   `tools/bench-output.sh` on the release build before and after. A slowdown
   of more than 5% stops the commit until the maintainer accepts it; the
   commit body gives the numbers.

## Later tmux versions

Port a later tmux commit by its behaviour into the current Rust code. Its test
must pass on a tmux build that has the commit. Until retmux has ported all of
the next tmux release, the test's first comment says `Fails on tmux 3.8 on
purpose:` and the report lists the difference. When the whole release is
ported, it becomes the reference.

## Commits

- One change per commit: a fix, a ported C commit, or a refactor.
- Subject: `type(scope): what changed` (`port`, `fix`, `feat`, `refactor`,
  `test`, `style`, `docs`, `build`). For a port, name the tmux commit in the
  body.
- Body: `Why:` (the problem, with the C behaviour), `What:` (the change),
  `Proof:` (the test, its result on tmux 3.8, on the previous build and now).
- For a `refactor` commit, `Proof:` gives the result of
  `tools/regress-suite.sh` before and after (and the speed numbers when rule 8
  applies).
- Do not commit plans, notes or logs (`tmux-*.log` is ignored).
