# AGENTS.md

Rules for people and coding agents who change tmux-rs.

## What this project is

tmux-rs is a Rust port of C tmux. The reference is C tmux 3.8: the source at
tag `3.8` of https://github.com/tmux/tmux and the `tmux` 3.8 binary. When
tmux-rs and tmux 3.8 do different things, tmux-rs is wrong, unless the
difference is on purpose and is in the "Differences kept for now" list of
`docs/tmux-rs-vs-tmux-report.html`.

## Code layout

- `src/` mirrors the C files: `window.c` is `src/window_.rs`, `cmd-new-window.c`
  is `src/cmd_/cmd_new_window.rs`, `compat/imsg.c` is `src/compat/imsg.rs`.
  Function and field names stay the same as in C, so a C commit can be
  ported line by line.
- `src/cmd_parse.lalrpop` is the command parser (C: `cmd-parse.y`).
- `regress/` has the shell test scripts (as in tmux, plus many new ones).
- `docs/tmux-rs-vs-tmux-report.html` compares tmux-rs with tmux 3.8.

## Build

- Rust 1.100 or later (`rust-version` in `Cargo.toml`).
- Needs libevent 2 (`libevent_core`) and a terminfo database.
- If only the versioned `libevent_core-2.1.so.7` is installed, add a link
  directory: see "From source" in `README.md`.
- `cargo build` must have 0 warnings. `cargo fmt --check` and
  `cargo clippy --all-targets` must be clean.

## Tests

- `cargo test` runs the unit tests.
- A regress script runs against the binary in `TEST_TMUX`:
  `cd regress && TEST_TMUX=$PWD/../target/debug/tmux-rs sh NAME.sh`.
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

## How to change code

1. Behaviour of C tmux 3.8 first. Port what C does, also when it looks odd.
   Make an improvement (hardening, a C bug that tmux-rs does not copy) a
   separate change, and add it to the list of differences in the report.
2. Undefined behaviour of C is not copied: a C read out of bounds, a use after
   free or an overflow becomes a safe check with the same visible result. C
   `u_int` arithmetic that wraps on purpose uses `wrapping_*` in Rust.
3. Write the failing test first (a regress script or a unit test), see it fail
   for the expected reason, then make the smallest fix.
4. New code is safe Rust where it can be. Each `unsafe` block that is not a
   plain port of C gets a `// SAFETY:` comment.
5. Bytes that are not valid UTF-8 are data: keep them (`&[u8]`, `CStr`), do not
   convert a C string to `String` on the way to storage or output.

## Commits

- One fix or one ported C commit per commit.
- Subject: `type(scope): what changed` (`port`, `fix`, `feat`, `test`, `style`,
  `docs`, `build`). For a port, name the tmux commit in the body.
- Body: `Why:` (the problem, with the C behaviour), `What:` (the change),
  `Proof:` (the test, its result on tmux 3.8, on the previous build and now).
- Do not commit plans, notes or logs (`tmux-*.log` is ignored).
