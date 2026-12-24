# Changelog

## main

- Add Kitty graphics: a program in a pane can show PNG, RGB and RGBA images, which a terminal with Kitty graphics or SIXEL draws and another terminal shows as text
- Add the flags `-s` and `-o` to `wait-for -E`: `-s` prints every event until the client exits, and `-o` is a format of what to print
- Add `{best}` and `{exact}` in targets: `{best}vim` takes the current, else the last used, else the first window when more than one matches, and `{exact}` is the same as `=`

## 0.5.2 - 2026-12-24

- Fix read-only clients that could close a pane: when a read-only client ends a mode, the pane stays. This is a security fix: update retmux and start its server again
- Fix read-only clients that could run commands: `#()` in a format of a read-only client runs nothing, and a `NAME=value` line of a read-only control client sets no variable
- Fix three cases that stopped the server: a search in copy mode with emacs keys whose match ends at the right edge of the screen, a SIXEL image in a floating pane that starts outside the window, and `split-window -f` of a floating pane that is almost as wide as the window
- Fix output of a pane that could stop or block the server: the return from the alternate screen after a resize, a repeat sequence after a resize, and thousands of colour queries at once
- Fix C1 control characters in the text of a pane, a title or a link: they do not go to your terminal, where they could write over another pane
- Fix the `git` word of the bar: a repository can no longer run a command by allowing a protocol in its config or with a filter name that is not valid UTF-8

## 0.5.1 - 2026-12-23

- Fix the session menu (right click on the session name) and the rename prompts: the name of a session or window and the title of a pane are always plain text. This is a security fix: update retmux and start its server again, because a running server keeps the old key bindings
- Add the flag `-n` to `rename-session`, `rename-window` and `select-pane -T`, as in tmux after 3.8: it takes the new name or title as it is, with no formats, and the default rename prompts use it
- Fix the restore (`@persist`) losing panes: a window with many small panes (more than 8 in 80x24) comes back with all of them

## 0.5.0 - 2026-12-21

- Add `retmux completion bash` and `retmux completion zsh`: a completion for `retmux` and `tmux`, with the commands and flags of the installed version and the sessions, windows, panes, buffers and options of the running server; the release archives have them as `completions/retmux.bash` and `completions/_retmux`
- Fix the clear of the screen (Ctrl+L): only the used lines go to the history, as in tmux 3.8, and no longer a screen of empty lines for each clear
- Fix the restore (`@persist`) losing names: the title of a pane comes back, and so does the name of a window that the tmux-window-name plugin named or that you named while the plugin is in use

## 0.4.0 - 2026-12-21

- Change the agents notices: an agent in the current window now also sends a notice and runs `@agent-done` and `@agent-blocked` when the terminal has no focus (needs `focus-events`)

## 0.3.0 - 2026-12-18

- Add systemd scopes on Linux: each pane runs in its own scope, as tmux 3.8 of the distributions does, so when memory is low `systemd-oomd` can stop one pane and not the whole server
- Add systemd socket activation on Linux, with no need for libsystemd
- Change the default of `default-terminal` to `tmux-256color`, as in tmux 3.8 (it was `screen`)
- Change the `git` and `hg` words of the bar: they run no code of the repository in the pane directory (filters, hooks, ssh command); `hg` must be 5.3 or later and `git` 2.26 or later
- Fix the flicker of a pane beside the agents sidebar, or beside another pane, when a program draws its last lines again (`dnf`)
- Fix `ssh hermes` or `man claude` showing as an agent: an argument of another program is not an agent
- Fix `attach-session -t` with a prefix of a session name or with `=name`
- Fix `find-window -C -N`, which showed all windows
- Fix `run-shell -d` with a fraction of a second, which did not wait for the fraction
- Fix the start directory when the client is in a symbolic link: the new session keeps the path of the link
- Fix new panes losing the control characters that the terminal was set to (`stty`)
- Fix stops of the server: `confirm-before` with an empty command, `capture-pane -p` with no client, an empty string in `user-keys`, a path of only slashes
- Fix text that is not valid UTF-8: names, paths, options, formats and messages keep their bytes, as in tmux 3.8
- Use less CPU time for commands, formats, layout changes, the copy mode search, and output with colours or UTF-8 text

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

