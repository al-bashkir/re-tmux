# Tests

```sh
cargo test                  # unit tests
cargo build                 # debug build, used by the regress scripts
cd regress
TEST_TMUX=$PWD/../target/debug/retmux sh new-session-size.sh   # one script
make                        # all scripts, one after the other
```

Each regress script starts its own server on the socket `-Ltest`. Do not run
two scripts at the same time: they stop each other's servers. Run a script
with `TEST_TMUX=/usr/bin/tmux` to see what C tmux does.

## RETMUX_TEST_SYSROOT

This environment variable is for tests only. The server reads it once, when it
starts. Its value is a directory that retmux puts in front of the Linux paths
under `/proc` and `/sys` that the data segments of the status bar read
(`/proc/stat`, `/proc/meminfo`, `/sys/class/power_supply` and so on). With it a
regress script gives fixed battery, CPU, memory, uptime, temperature and network
values. It does not apply to `tmux-ram-usage` (that segment always reads the
real `/proc`), to `network-vpn` (it asks the system for the addresses), to the
words of one client (`cwd`, `attached-clients`, `synchronize-panes`,
`ssh-session`, `continuum`), or to the tool words (they run tools; the one
exception is the AMD part of `gpu-usage`, `gpu-ram-usage` and `gpu-power-draw`,
which reads `/sys/class/drm` through it). If it is not set, retmux uses the real
paths. See `regress/bar-data.sh` and `regress/bar-tools.sh`.

## RETMUX_TEST_BAR_TIDY

This environment variable is for tests only. The server reads it once, when it
starts. Its value is a number of seconds. It replaces the 60 seconds after which
retmux removes a command segment of the status bar that no bar showed, and
stops its process (see "Your own segments" in [bar.md](bar.md)). With it a
regress script does not wait for a minute. A value that is not a number is
ignored. If it is not set, retmux uses 60 seconds. See `regress/bar-plugin.sh`.

## RETMUX_TEST_PERSIST_MS

This environment variable is for tests only. The server reads it once, when it
starts. Its value is a number of milliseconds. It replaces the times of the
automatic save (see [persist.md](persist.md)): the 5 seconds that a change must
be old, the 60 seconds between two saves of the screen text of a pane, the 5
seconds between two checks for changes with no event, and the one second
between two ticks of the timer. With it a regress script does not wait for
seconds. A value that is not a number above 0 is ignored. If it is not set,
retmux uses the times above. See `regress/persist-save.sh`.

## RETMUX_TEST_PERSIST_BACKUP_MS

This environment variable is for tests only. The server reads it once, when it
starts. Its value is a number of milliseconds. It replaces the hour that must
pass between two backups in `snapshots/` (see [persist.md](persist.md)). With
it a regress script gets the 24 backups in a short time. A value that is not a
number above 0 is ignored. If it is not set, retmux uses one hour. See
`regress/persist-stop.sh`.

## Tests of the tool words

The tool words of the status bar (see "Tool segments" in [bar.md](bar.md)) run
tools. A test must never run the real tool of the machine (a real `kubectl`, a
real `curl`, the VPN of the machine) and must not use the network. The scripts
use a fake tool:

- The script makes a directory `$FAKE` and writes an executable `#!/bin/sh`
  script for each tool in it, named as the tool (`kubectl`, `ping`, `curl`,
  `tailscale` and so on). A fake can log its arguments to a file, so the test
  can see what the word asked for.
- The script puts that directory first in the PATH of the server, before it sets
  `@bar`: `set-environment -g PATH "$FAKE:/usr/bin:/bin"`. The tool words run
  their tools with the global environment of the server, so they find the fake
  first. `regress/bar-data.sh` does the same with a fake `tailscale`, so the
  real one never runs.
- A hostile value (a ping server `x; touch FILE`) is set as an option, and the
  test checks that the file does not exist and that the fake got one argument.
- For a tool that never ends, the fake is a loop. The test counts its processes
  with `ps` by the unique path of the fake script (never by the name of a
  process) and ends the one process with `kill` and its PID.

The scripts for the tool words. Each one fails on tmux 3.8 on purpose (tmux 3.8
has no `@bar`):

- `regress/bar-git.sh`: the `git` word with a real git in a temporary repository.
  The name of the directory has a quote, spaces and a `#`. It checks a clean
  repository, a changed one, a branch name with a `#`, a directory that is not a
  repository, `@bar-git-no-repo-message`, and that a command segment of the same
  name wins. The script is skipped when `git` is not installed.
- `regress/bar-vcs.sh`: `hg`, `fossil` and `terraform`. The `hg` part uses a real
  `hg` (it is skipped when `hg` is not installed), also from a subdirectory of
  the repository. The `fossil` part uses a fake `fossil`. The `terraform` part
  uses directories with and without `.terraform`.
- `regress/bar-tools.sh`: `kubernetes-context`, `krbtgt`, `network`,
  `network-ping`, `network-public-ip`, `weather`, the GPU words (NVIDIA with a
  fake `nvidia-smi`, AMD with a fixture tree in `RETMUX_TEST_SYSROOT`), `mpc`,
  `playerctl`, `spotify-tui`, `spr` (with the real `jq`, skipped when it is not
  installed), `mac-player` (shows nothing off macOS) and the Tailscale branch of
  `network-vpn`. It also checks hostile values, a tool that never ends (it runs
  once only), and a tool that exits with 127.

A pitfall of these tests: before an entry has its own first result, the word
shows the last result of the same word. So a check that follows another check
of the same word can pass on the old result. Order the checks so that stale data
cannot pass: after a change of an option that changes the command, wait for a
text that the check before did not show, and not for a text that can be the old
one.

## Test of the shell completions

`regress/completion.sh` runs `bash` and `zsh` with `retmux completion SHELL` in a
pane, types the same lines and Tab in each, and reads the screen. A shell that
is not installed is skipped. It fails on tmux 3.8 on purpose.

## Tests of the automatic save and restore

The scripts for [persist.md](persist.md). Each one fails on tmux 3.8 on purpose
(tmux 3.8 has no `@persist`). Each script sets its own `XDG_STATE_HOME` in its
temporary directory, so no script writes under the real `$HOME`, and it starts
its servers with a configuration file that has `set -g @persist on`. The
programs in the panes are scripts of the test, run by their absolute path, so a
restore never types a bare program name. `RETMUX_TEST_PERSIST_MS` makes the
times short.

- `regress/persist-save.sh`: the save. The names of sessions (with a quote, a
  `#` and a `$`), windows and directories, a program of the list, the screen
  text, the modes of the files (0700 and 0600), a pane with endless output that
  does not block a save, a directory that cannot be written (the server keeps
  running and the next save works), `@persist-text off`, and `@persist off`.
- `regress/persist-stop.sh`: what the state does at a stop. A SIGTERM
  (`kill-server`) writes nothing. The last session closed by hand gives an
  empty state before the server exits. Backups: the newest 24 stay, and a
  backup has no screen text (it uses `RETMUX_TEST_PERSIST_BACKUP_MS`).
- `regress/persist-restore.sh`: the restore after `kill-server`. Names,
  indexes, layouts, zoom, active and last window, active pane, directories,
  screen text with colours, a directory that is gone, a program typed again
  (also `nvim -S Session.vim`), an agent in its conversation, a session whose
  name exists already, a `state.json` that does not decode (moved to
  `state.json.bad`), and a layout that does not fit its panes.
- `regress/persist-names.sh`: the names after a restart. The title of a pane, a
  window with its own `automatic-rename-format`, and a window that the user
  named with the mark of the tmux-window-name plugin.
- `regress/persist-many-panes.sh`: a window with many small panes comes back
  with all of them: the layout, the active pane and the title of each pane.
- `regress/persist-attach.sh`: a bare `new-session` from a client that is not
  attached yet attaches to the restored last session, once; flags do not use it
  up; a client that is attached already makes a new session. The clients run in
  panes of an outer server on `-Ltest2`.
- `regress/persist-hooks.sh`: the files in `contrib/agents/`. The hook commands
  of Claude Code, Codex, Gemini CLI and Antigravity CLI are read from the JSON
  files with `jq` and run with `sh -c`, as the agents run them (a Claude Code
  subagent and a Codex thread that is not the event's report no ID; the
  Antigravity hook prints `{}`). The extension for pi and omp and the opencode
  plugin run under `node` with a fake agent and a fake `retmux`. The script
  needs `jq`, `node` for the extension parts, and `/proc`.
- `regress/persist-saves.sh`: `list-saves` and `restore-save`. The list of a
  running server, then `restore-save` with the server stopped: bad numbers
  change nothing, backup N becomes `state.json` and the old state becomes
  backup 1 with no screen text, and the next start restores backup N. A socket
  with no state starts no server.
- `regress/agent-setup.sh`: `setup-agents` in a temp HOME with fake agents on
  `PATH`. The merges keep other keys and hooks and replace an older retmux
  hook; a backup, a symlink and a hard link are kept; a second run changes no
  file; an unknown or missing name and a file that `jq` cannot read change
  nothing; the table and the answer read from stdin. It needs `jq`.
- `regress/agent-session-id.sh`: `set-agent-state -i` and `#{pane_agent_session}`:
  an ID is recorded and replaced, an invalid ID is an error and changes nothing,
  a pane with no agent gets none, and the ID goes when the agent ends. It fails
  on tmux 3.8 because tmux 3.8 has no agents.
- `regress/agents-ignore.sh`: `@agents-ignore`. A fake `claude --print` that
  runs inside `$(...)` gives no agent state, from its output or from a
  `set-agent-state` report; the same fake without `--print` is an agent. An
  empty option makes the run an agent, and `set -gu` drops it again. It needs
  `/proc` and fails on tmux 3.8, which has no agents.
- `regress/agents-ignore-exit.sh`: a run that has exited is not an agent. A
  fake `claude` (with `--print` and without) exits at once and stays a zombie,
  because `exec sleep` takes the place of its parent; then the pane writes a
  word, and its name check sees the zombie: the pane gets no agent state. It
  needs `/proc` and fails on tmux 3.8, which has no agents.
- `regress/agent-name.sh`: the name of an agent. A fake `claude` reports
  `app=myagent` with OSC 7501, then prints after a name check is due: the
  `@agent-done` hook gets `myagent`, not the process name. A report of
  `app=claude-code` gives `claude`. It needs `/proc` and fails on tmux 3.8,
  which has no agents.
