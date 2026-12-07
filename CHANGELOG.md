# Changelog

## main

## 0.2.3 - 2026-12-07

- Fix the order of the sessions segment of the bar: the sessions are in the order of their names, as `switch-client -n` and `-p` go, not in the order they were made

## 0.2.2 - 2026-12-07

- Fix `@agents-ignore`: a run such as `claude --print` in a shell function no longer becomes an agent (and opens the sidebar) as it starts or exits

## 0.2.1 - 2026-12-07

- Add `retmux setup-agents`: find the coding agents on the machine and install their session hooks
- Add `retmux list-saves` and `retmux restore-save N`: show the saved state and its backups, and go back to a backup
- Add session hooks for Gemini CLI, Antigravity CLI and opencode, and restore Gemini CLI in its conversation
- Add `@agents-ignore`: agents run for one prompt (`claude --print` in a shell function) are not shown as agents
- Fix the agent name in the sidebar changing between `claude` and `claude-code`: the name that a program reports stays, and an alias shows as the main name
- Fix the Linux release archives: retmux links libevent statically and starts without libevent installed
- Fix `cargo build --features static` on Linux: the build finds `libevent_core.a` through pkg-config

## 0.2.0 - 2026-12-07

Not released: the Linux builds of its release run failed. Its changes are in 0.2.1.

## 0.1.0 - 2026-12-06

- Hard fork of tmux-rs: the project, crate, library and binary are now `retmux`
- Port tmux 3.8: its commands, options, formats and key bindings (tmux-rs stops at 3.5a)
- Add read-only checks that tmux 3.8 does not have (copy mode, menus, prompts, send-keys, control clients)
- Add `retmux.conf`, read after the tmux configuration files
- Add a sidebar of AI coding agents, with their states and notifications
- Add an own status bar: segments in the order you choose, optional Powerline joins
- Add automatic save and restore of sessions, programs and agents (`set -g @persist on`)
- Change the socket path to /tmp/retmux-UID/
- Rename the format `#{tmux_rs_version}` to `#{retmux_version}`
- Rename the build variable `TMUX_RS_DISABLE_HOMEBREW_LIBS` to `RETMUX_DISABLE_HOMEBREW_LIBS`
- Read terminfo with the terminfo-lean crate: ncurses is no longer linked
- Fix many crashes and overflow panics
- Use less unsafe code
- Add release archives for x86_64 and aarch64 Linux and aarch64 macOS

## 0.0.3

- Add sixel support
- Improved macOS installation process
- Change tmux-rs socket path to /tmp/tmux-rs-1000/
- Refactoring to use more Rust idioms and reduce unsafe code
- Fixed unnecessary cursor updates causing high CPU usage
- Fixed panic in debug build due to subtraction overflow in `grid_view_delete_cells`
- Fixed path display issues (due to incorrect strrchr implementation)
- Fixed mouse mode issues (selecting window by mouse, etc.)
- Fixed multiple bugs due to incorrect bitwise negation translation
- Fixed memory leak due to shadowing
- Fixed clear terminal on vim close (alternate screen check in `screen_write_alternateoff`)
- Fixed broken display-message command
- Fixed hex color parsing logic

## 0.0.2

- macOS and linux aarch64 supported added
- fixed numerous crashes
- fixed broken command line argument parsing
- Slightly improved panic log generation
- XDG\_CONFIG\_HOME now included in default config path
- added support to configure some variables at build time using environment variables:
  - TMUX\_VERSION
  - TMUX\_CONF
  - TMUX\_SOCK
  - TMUX\_TERM
  - TMUX\_LOCK\_CMD

## 0.0.1

initial release

