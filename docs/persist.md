# Automatic save and restore (retmux only)

retmux can save its sessions, windows and panes by itself, and build them
again when the server starts. You press no key to save and no key to restore.
tmux 3.8 does not have this feature. If `@persist` is not on, retmux writes and
reads no file for it, and does what tmux 3.8 does.

## Turn it on

```text
set -g @persist on
```

Put it in [`retmux.conf`](retmux-conf.md). The server reads the option once a
second, so you can also set it at run time: it starts to save at once, and the
first file comes about 5 seconds later. A restore happens only when the server
starts, so for a restore the option must be in the configuration.

## What comes back

| Saved and restored | Not saved |
| --- | --- |
| Sessions, with name and order | Running processes |
| Windows, with index, name, active window and last window | Session groups |
| Panes, with title, the layout (also floating panes), zoom and active pane | Windows linked into more than one session |
| The directory of each pane | Options that you set at run time |
| The screen text of each pane, with colours and history | The environment of a session |
| Programs of a list (see "Programs") | Marks and paste buffers |
| Agents, in their conversation (see "Agents") | Shell history |
| | Images in the panes |

Processes do not survive a stop: each pane gets a new shell. The saved screen
text comes back as text above the prompt of that shell. A program that is not
in the list is not started again, and its pane is a shell in its directory.

A session of a group and a window that is linked into more than one session
are saved in each session that has them. After a restore they are separate
sessions and separate windows.

A window that you named keeps its name. A window that has an automatic name
gets automatic names again. A window that has its own `automatic-rename-format`
keeps that format. The mark of the tmux-window-name plugin that a window has a
name from you (`@tmux_window_name_enabled`) is kept too, so the plugin does not
name that window again.

A pane gets its saved title back. A program that sets a title, for example the
shell, replaces it.

## When it saves

- A change of the structure (a session, window or pane is made, closed,
  renamed or moved; a layout, zoom, active window or active pane changes;
  `select-pane -T` sets a title) is written 5 seconds after the last change. A change that comes in the meantime
  moves the time.
- A change that has no event (the directory of a pane, the program in front)
  is found by a check every 5 seconds.
- The screen text of a pane is written with the next save, at most once in 60
  seconds for each pane, and only when the pane printed something since. Text
  never moves the 5 seconds: a pane with endless output does not stop a save.
  A title that a program sets is also written with the next save.
- A pane that is in the alternate screen (for example nvim) saves the lines of
  its main screen that are visible, not the screen of the program.
- A program counts only after it has been in front for 5 seconds.

Saves run in a thread of their own, so the server does not wait for the disk.

### Nothing is saved at a stop

When the server gets SIGTERM or SIGINT, it writes nothing. `kill-server` is
the same case. At a reboot, the system sends SIGTERM to all processes. Your
programs (nvim, the agents) end first, and their panes fall back to their
shells. A save at that time would record "a shell in each pane", and the
programs would not come back. The file keeps the state from before the stop
began.

The exception is a session that you close yourself. When the last session
ends and the server exits, retmux writes an empty state at once, so the
closed sessions do not come back at the next start.

If you close something and run `kill-server` less than 5 seconds later, the
close was not written yet and the item comes back.

## Where

The files are in `$XDG_STATE_HOME/retmux/KEY/`. Without `XDG_STATE_HOME` (or if
it is not an absolute path), the directory is `~/.local/state/retmux/KEY/`.

`KEY` comes from the path of the server socket (`#{socket_path}`): the leading
`/` is cut, and each byte that is not a letter, a digit, `.`, `_` or `-`
becomes `_`. The socket `/tmp/retmux-1000/default` has the key
`tmp_retmux-1000_default`. Each server, also each `-L` or `-S` one, has its own
directory.

| Path | Content |
| --- | --- |
| `state.json` | Sessions, windows, panes, directories, programs, agents |
| `text/N.txt` | The screen text of the pane with the ID `N` |
| `snapshots/state-TIME.json` | A backup: at most one in an hour, the newest 24 stay |

A backup has the layout and no screen text. A state with no session makes no
backup. To go back to a backup, see "Going back to a backup".

A write goes to a file `NAME.tmp` first, then `fsync` and `rename`, so a reader
sees the old file or the new one. The text files are written before the
`state.json` that names them.

A `state.json` that retmux cannot read (you edited it, or it is from another
version) is moved to `state.json.bad`, an older `.bad` is replaced, and the
server starts as usual. If the server has no home directory and no
`XDG_STATE_HOME`, it saves nothing.

Retmux writes what it does with the files to the server log. Start the server
with `-v` to get it.

## Going back to a backup

`retmux list-saves` shows the saved state of the server of the socket (`-L`
and `-S` select the socket, as for each command) and its backups. It does not
start a server, and it does not change a running one.

```text
$ retmux list-saves
Server /tmp/retmux-1000/default: not running
State: ~/.local/state/retmux/tmp_retmux-1000_default
#    Saved             Sessions  Windows  Panes  Agents  Names
now  2026-12-07 10:57  2         3        4      1       main, notes
1    2026-12-07 10:12  2         3        4      1       main, notes
2    2026-12-07 09:40  1         1        1      0       main
Go back to a backup: retmux kill-server, then retmux restore-save N.
```

- `now` is `state.json`: the next start of the server restores it.
- The backups have numbers from 1, the newest first.
- `bad` is `state.json.bad`, if it exists.
- `Agents` is the number of panes with a saved agent. `Names` are the names of
  the sessions, cut after 40 bytes.
- A file that retmux cannot read shows `cannot read:` and the cause.

To go back to backup N:

1. Run `retmux kill-server`. It writes nothing, so `state.json` does not
   change. `restore-save` does not work while a server answers on the socket,
   because that server would write over the restored state at its next save.
2. Run `retmux restore-save N`. The current `state.json` becomes backup 1
   (without screen text, as the other backups), then backup N becomes
   `state.json`. The other backups move down one number.
3. Run `retmux`. The server starts and restores backup N.

A backup has no screen text, so the panes come back without their old text. A
number that is not in the list, or a backup that retmux cannot read, changes
nothing.

## Options

All are user options. The server reads them when it saves, and once at the start
for a restore.

| Option | Default | Meaning |
| --- | --- | --- |
| `@persist` | `off` | Turns the feature on. |
| `@persist-text` | `on` | Saves and restores the screen text of the panes. With `off`, the text files are removed at the next save. |
| `@persist-programs` | `vi vim view nvim emacs man less more tail top htop` | The programs that start again. The words are separated by white space and match the name of the program in front of the pane. |
| `@persist-agents` | `on` | Starts agents again in their conversation (see "Agents"). |
| `@persist-NAME-command` | not set | The line that is typed to start the program or the agent `NAME` again, in place of the built-in rule. For an agent, `{id}` in it is replaced by the session ID, quoted for the shell. |

`@persist-text`, `@persist-agents` and `@persist-programs` can also be set at
run time: the next save uses them, and the next restore uses what they are at
the start of the server.

Example: start `top` with another delay, and start `claude` through your own
wrapper.

```text
set -g @persist-top-command 'top -d 5'
set -g @persist-claude-command '~/bin/my-claude --resume {id}'
```

## Programs

After the shell of a pane starts, retmux types a line into it, as `send-keys`
does. When you quit the program, the shell is there. The line can show twice
on the screen: once as the echo of the terminal, and once after the prompt of
the shell.

The line for a program of `@persist-programs` is:

- for `vi`, `vim` and `nvim`, when the directory of the pane has a
  `Session.vim`: `PROGRAM -S Session.vim`, where `PROGRAM` is the saved path
  of the program. `:mksession` writes `Session.vim`. retmux does not write it,
  so it is as old as your last `:mksession`;
- else the saved command line, with each word quoted for the shell;
- or the value of `@persist-NAME-command`, if you set it. `NAME` is the name of
  the program without its directory, for example `nvim`.

Nothing from the screen text is ever run.

## Agents

An agent comes back in its own conversation when retmux knows its session ID
and the agent is in this table. The ID comes from the agent itself (see "How an
agent tells its ID"). `{id}` is the ID, quoted for the shell.

| Agent (the first name is the main one, the others are aliases) | Command that is typed |
| --- | --- |
| `claude`, `claude-code` | `claude --resume {id}` |
| `codex` | `codex resume {id}` |
| `gemini` | `gemini --resume {id}` |
| `pi` | `pi --session {id}` |
| `agy`, `antigravity`, `antigravity-cli` | `agy --conversation {id}` |
| `omp` | `omp --resume={id}` |
| `cursor-agent`, `cursor` | `cursor-agent --resume {id}` |
| `grok`, `grok-build` | `grok --resume {id}` |
| `copilot`, `github-copilot`, `ghcs` | `copilot --resume={id}` |
| `devin`, `devin-cli` | `devin --resume {id}` |
| `droid` | `droid --resume {id}` |
| `kimi`, `kimi-code` | `kimi --session {id}` |
| `qodercli`, `qoderclicn`, `qoder`, `qodercn` | `qodercli --resume {id}` |
| `qwen`, `qwen-code` | `qwen --resume {id}` |
| `letta`, `letta-code` | `letta --conversation {id}` |
| `opencode`, `opencode2`, `open-code` | `opencode --session {id}` |
| `kilo`, `kilo-code` | `kilo --session {id}` |
| `hermes`, `hermes-agent` | `hermes --resume {id}` |
| `mastracode`, `mastra-code` | `mastracode --thread {id}` |

An agent with no ID, or that is not in the table, comes back as a shell (or as
a program of the list, if its program is in the list). `@persist-NAME-command`
replaces the table command for the agent `NAME`; use the name that the agent
has in the sidebar. An ID must be 1 to 256 bytes of letters, digits and
`. _ : / = -`. A saved ID that does not match is not used.

### How an agent tells its ID

The agent runs `retmux set-agent-state -t "$TMUX_PANE" -i ID` when its session
starts (see [agents.md](agents.md)). A `/clear`, a resume or a fork starts a
new session, and the agent reports the new ID. `retmux setup-agents` installs
the hook of each agent for you:

```text
$ retmux setup-agents
  Agent     Found                         retmux hook
1 claude    ~/.claude, claude on PATH     not installed
2 codex     ~/.codex, codex on PATH       installed
Not found: pi, omp, gemini, agy, opencode
Set up which agents? Numbers or names, "all", Enter for none: 1
claude: changed ~/.claude/settings.json (old file: ~/.claude/settings.json.retmux-backup)
Start these agents again: an agent reads its hooks when it starts.
```

- retmux finds an agent by its configuration directory (or file) or by its
  command on `PATH`.
- The state of the hook is `installed`, `not installed`, `update` (an older
  retmux hook), `needs jq` or `cannot read` (a file that `jq` cannot read).
- The answer is numbers or names, with spaces or commas between them. Enter
  sets up no agent. A number or a name that is not in the table changes
  nothing.
- `retmux setup-agents NAME...` sets up the named agents and asks nothing.
  `all` is all the agents found.
- It does not start a server.

retmux writes into the settings of an agent only when you run `setup-agents`.
A file that it changes keeps its old content in `FILE.retmux-backup`. The new
content is written into the same file, so a symlink or a hard link (for example
to a dotfiles repository) stays. In a JSON file, the other keys and hooks stay,
and an older retmux hook is replaced. A second run changes nothing. If `jq`
cannot read a file (for example a `tui.jsonc` with comments), retmux does not
change the files of that agent: merge them by hand. Start an agent again after
the setup: an agent reads its hooks when it starts.

| Agent | Where the hook goes | Notes |
| --- | --- | --- |
| Claude Code (`claude`) | A `SessionStart` hook in `~/.claude/settings.json` (or `$CLAUDE_CONFIG_DIR/settings.json`) | The hook skips a subagent. It needs `jq`. |
| Codex (`codex`) | A `SessionStart` hook in `~/.codex/hooks.json` (or `$CODEX_HOME/hooks.json`) | Hooks must be on: `hooks = true` under `[features]` in `config.toml`. Codex asks you to trust the changed file. The hook skips a thread that is not the one of the event. It needs `jq`. |
| pi (`pi`) | `~/.pi/agent/extensions/retmux-agent-state.ts` | |
| omp (`omp`) | `~/.omp/agent/extensions/retmux-agent-state.ts` | |
| Gemini CLI (`gemini`) | A `SessionStart` hook in `~/.gemini/settings.json` | It needs `jq`. |
| Antigravity CLI (`agy`) | The hook `retmux` in `~/.gemini/config/hooks.json`, on `SessionStart` and `PreInvocation` | It needs `jq`. |
| opencode (`opencode`) | The TUI plugin `retmux-tui-session.js` in `~/.config/opencode/` (or `$XDG_CONFIG_HOME/opencode/`), in the `plugin` list of `tui.jsonc` (or `tui.json`) | For opencode 2.x. It reports the session that the TUI shows; for a subagent, the top session. |
| Any other tool | Run `retmux set-agent-state -t "$TMUX_PANE" -i ID` from its own hook, when a session starts. | |

The extension of pi and omp reports the session file when its path is
absolute, else the session ID. The extension and the opencode plugin run
`retmux` with no shell, only when `TMUX_PANE` is set, ignore errors, and wait at
most 2 seconds.

To install by hand, use the files of `contrib/agents/`. Merge a JSON file into
the file of the agent: if your file has a `SessionStart` list already, add the
entry to that list. Copy a `.ts` or `.js` file.

## Starting

After a restore, a bare `retmux` (no flag, no argument), typed in a terminal
that is not attached to a session, attaches to the session that you used last
(the saved last session). It does so once for each server, the first time. A
second bare `retmux` makes a new session as before.

- A `retmux` with a flag or an argument (`new -d -s x`, `new -x 90`) does not
  use that first time up.
- A `new` that you type in the command prompt of a client that is attached
  already makes a new session, as in tmux 3.8, and it does not use the first
  time up either.
- With `@persist` off, or when nothing was restored, a bare `retmux` makes a
  new session as in tmux 3.8.

For a start by name, use the tmux way: `retmux new -A -s main` attaches to the
session `main` if it exists, else it makes it.

A saved session whose name exists already is skipped: it is not merged with
the existing one. The restore runs after the configuration, so a session that
your configuration makes (for example `new-session -d -s main`) has the name
first, and the saved session of that name is not restored. With `@persist` on,
do not make sessions in the configuration. A `new-session -s main` without
`-A` fails with `duplicate session: main` when the restore made `main`, as in
tmux.

## A directory that is gone

A pane starts in its saved directory. If the directory is gone, the pane starts
in the nearest parent that exists (in your home directory, if none exists), and
the first line of its text says so, for example `retmux: /a/build is gone,
started in /a`. Linux marks the directory of a shell whose directory was removed
as `NAME (deleted)`. retmux drops this mark, and if the directory exists again,
the pane starts in it.

## Throwaway servers

Each socket saves its own state. A server that you start for a test, for example
`retmux -L test`, reads `retmux.conf` as well, so with `@persist on` it also
saves, and restores at its next start. Start test servers with a configuration
that has no `@persist`:

```text
retmux -L test -f /dev/null new -d
```

## Security

The state directory has the mode 0700, and the files have the mode 0600. They
are created with these modes, so there is no moment when other users can open
them.

The screen text can hold secrets: a password that you typed in an echoed line,
a token that a program printed. The text is on by default. To keep the text
off the disk:

```text
set -g @persist-text off
```

The text files are removed at the next save. The layout, the directories, the
programs and the agent IDs stay in `state.json`.

At a restore, the only things that retmux types are the saved command lines of
the programs of the list (quoted), the built-in forms for `vi`, `vim` and
`nvim`, the agent commands with a checked ID (quoted), and your own
`@persist-NAME-command`. A hand-edited file cannot make retmux type more than
this. Of the saved text, retmux replays the letters and the colours only: other
escape sequences and control bytes are dropped, so the text cannot move the
cursor, set a title or write to the clipboard.

## Limits

- A crash or a power loss can lose the last 5 seconds of changes, plus up to one
  check. New screen text can be a minute old.
- A program that ran for less than 5 seconds before the stop is not started
  again.
- The restore types the line into the shell. It does not check that the program
  is installed.
- A pane that cannot start stops the making of its window: the panes after it
  are not made, and the window is tiled. A window or a session that cannot be
  made is skipped. A session with no usable name (empty, or not UTF-8) is
  skipped.
- If the saved layout does not fit the panes that were made (an edited file, a
  pane that did not start), the window gets the `tiled` layout.
- Only the main screen is saved. For a pane in the alternate screen, the history
  of the main screen is not saved, only its visible lines.
- Environment, options set at run time, marks and buffers are not saved (see
  "What comes back").
- A restore happens once, when the server starts, and only with `@persist` on in
  the configuration. A message about a failed restore or save goes to the server
  log (`-v`), not to a client.
