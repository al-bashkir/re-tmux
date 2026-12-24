# Agents (retmux only)

retmux can show the AI coding agents that run in its panes, as
[herdr](https://github.com/ogulcancelik/herdr) does. tmux 3.8 does not have
this feature. If no pane runs an agent and the sidebar is hidden, retmux does
what tmux 3.8 does. Only `display-message -a` lists three more formats.

## The sidebar

`prefix a` (the command `toggle-agents`) shows a column on the left. It lists
the agents of all sessions, windows and panes of the server. The windows are
narrower while the sidebar shows, and the status line keeps the full width.
`@agents-width` sets the most columns of the sidebar (default 30, at most a
third of the terminal).

With the side status line (the option `side-status` of tmux 3.9), the side
status line is at the edge of the terminal, left or right, and the sidebar is
between it and the windows. The sidebar then takes at most a third of the
columns that the side status line leaves.

By default, each agent has two rows. The first row has a coloured icon, the
session name in bold, the agent name dimmed, and the state at the right. The
second row has the window name and the place where the agent works: the git
branch of its working directory if the directory is in a git work tree, else
the directory in a short form. In the short form `~` is the home directory and
each directory except the last is cut to its first letter, for example
`~/P/W/j/workDir`. retmux reads the branch from `.git/HEAD` once a second,
without running git.

`@agents-rows` sets how many rows an agent takes. With `1`, an agent has the
first row only. With `2` (the default, also for any other value), it has the
two rows above. With `3`, it has the first row, then a row with the window
name, then a row with the place (the branch, or the short form of the
directory). The third row is empty if the place is not known. A mark or a
selection covers all rows of an agent, and a click on any of them goes to that
agent.

Text that does not fit gets an ellipsis (`…`). A name or a branch loses its
end, and a path loses its start.

If not all agents fit in the rows of the terminal, the sidebar shows a page
of them, and the border column below the title becomes a scroll bar. `▲` at
its top means that more agents are above the page, and `▼` at its bottom means
that more agents are below it. Between them, `┃` is the thumb: its length is
the part of the list that shows, and it moves down as the page moves. It is at
the top on the first page and at the bottom on the last page. When all agents
fit, the border is a plain line. The page follows the selection.

## Keys

When you open the sidebar with `prefix a`, it has the focus. `Up`/`k` and
`Down`/`j` move the selection, `Enter` goes to the selected agent
(`switch-client`), `Escape` gives the focus back to the pane, and `q` closes
the sidebar unless it is kept open. Any other key ends the focus and goes to
the pane. The prefix and the key bindings work as usual.

`prefix a` closes a focused sidebar (unless it is kept open) and gives the
focus to a sidebar that does not have it. If `mouse` is on, a click on an
agent goes to it and the wheel moves the selection. With `mouse-pointer` on,
the pointer over the sidebar is the one for an empty area.

## Open by itself

`set -g @agents-sidebar MODE` (a session or a global option) lets the sidebar
open without a key:

- `manual`: only you open and close it. This is the default, and the value
  for any other word.
- `start`: it opens when a client starts (gets its first session). You can
  close it.
- `always`: it stays open.
- `agents`: it stays open while at least one agent exists on the server, and
  closes when the last one goes, unless you opened it by hand.

While the sidebar is kept open, `prefix a` and `q` only move the focus and
never close it. A sidebar that opens by itself does not get the focus: your
keys stay with the pane until `prefix a` gives the focus to the sidebar. A
change of the option takes effect within a second while an agent runs.
Otherwise it takes effect at the next attach, session change, `prefix a` or
agent.

## Icons and colours

The icon of every state is a dot (`●`), and its colour shows the state. With
`set -g @agents-icons nerd`, each state gets its own icon from a
[Nerd Font](https://www.nerdfonts.com/): a spinner (working), an exclamation
mark in a circle (blocked), a check mark in a circle (done) and an empty
circle (idle). The terminal must use a Nerd Font. Any other value of
`@agents-icons` means `dot`. `@agents-icon-working`, `-blocked`, `-done` and
`-idle` replace the icon of one state with a text of at most two cells.

The icons have the tmux theme colours `themeyellow` (working), `themered`
(blocked), `themegreen` (done) and `themelightgrey` (idle).
`@agents-colour-working`, `-blocked`, `-done` and `-idle` change them. The
border of the sidebar has the colours of `pane-border-style`.

The session, the window and the branch have colours too. Each one has an
option, and its value is a style, as for `message-style`:

- `@agents-session-style` is the style of the session name. The default is
  `bold,fg=themeblue`.
- `@agents-window-style` is the style of the window name. The default is
  `fg=themecyan`.
- `@agents-branch-style` is the style of the git branch. It is also the style
  of the short path that shows when the directory has no branch. The default is
  `fg=thememagenta`.

A style can have colours and attributes, for example `fg=#bd93f9,italics`. The
value `default` gives plain text. A value that is not a style also gives plain
text. When you unset the option (`set -gu`), the default is back. The agent
name stays dim, and the state word and the icon keep their colours.

On the row of the current agent (see below), the mark has the background. A
text keeps its own foreground, unless that is the default one or the same as
the mark background: then it takes the foreground of the mark. The attributes
of the style and of the mark are both used.

The agent of the pane that you are in has a mark, as in herdr: its rows take
the colours of `message-style` (the colours that your theme gives to
messages), or of `@agents-current-style` if you set it (a style, for example
`bg=#6272a4`). The mark shows whether or not the sidebar has the focus. A
pane that runs no agent marks no row.

## Go to the next agent

`next-agent` and `previous-agent` go to the next or the previous agent in the
order of the sidebar, and wrap around at the end. With `-a`, they go only to
agents that are `blocked` or `done`. They have no default key. Bind them in
[`retmux.conf`](retmux-conf.md), for example `bind N next-agent` and
`bind P previous-agent`.

For a key without the prefix (`bind -n`), do not use `M-[`, `M-]`, `M-O`,
`M-P` or `M-_`. These keys are the bytes `ESC [`, `ESC ]`, `ESC O`, `ESC P`
and `ESC _`, and terminal replies start with them. When a reply arrives in two
parts (more likely with a small `escape-time`), the binding runs and takes the
start of the reply, and the program in the pane gets the rest as typed keys.
tmux 3.8 does the same. `M-{` and `M-}` are safe, for example
`bind -n M-\} next-agent` and `bind -n M-\{ previous-agent`.

## States

- `working`: the agent shows a sign of work.
- `blocked`: it needs input.
- `done`: it stopped while you did not look at it.
- `idle`: it stopped, and you saw it.

`#{pane_agent_state}` gives the state of a pane (empty if the pane does not
run an agent). `#{window_agent_state}` gives the most urgent state of the
agents of a window (`blocked`, then `done`, `working`, `idle`), for example
for the window list. A status line that shows them changes at once when an
agent changes.

`#{pane_agent_session}` gives the session ID that the agent of the pane
reported with `set-agent-state -i` (see "The session ID"). It is empty when the
pane has no agent or the agent reported no ID.

## Notifications

When an agent in a window that no client shows becomes `done` or `blocked`,
retmux tells you in the ways that `@agents-notify` gives (words separated by
spaces or commas; the default is `terminal`):

- `terminal`: a desktop notification through the terminal of each client:
  OSC 9 for Ghostty, iTerm2 and WezTerm, OSC 99 for kitty, OSC 777 for foot.
  retmux finds the terminal from `TERM_PROGRAM`, `LC_TERMINAL` and
  `KITTY_WINDOW_ID` of the client, then from the version reply of the
  terminal (this also works over ssh), then from `TERM`. Other terminals, and
  a client inside another tmux, get no notification: use `message` or a hook
  there. foot shows no notification while its window has the focus. To see
  notices while you work in foot, set `inhibit-when-focused=no` in the
  `[desktop-notifications]` section of `foot.ini`.
- `message`: a message in the status line, such as
  `agent claude in main:1.0 is done`.
- `system`: a desktop notification that the server shows itself
  (`notify-send` on Linux, `osascript` on macOS), once for each notice
  whatever the number of clients. It also works when no client is attached
  and while the terminal window has the focus. retmux reads `system` from the
  global option only (`set -g @agents-notify ...`), while `terminal` and
  `message` can differ for each client. On a remote server, the notification
  shows on the server. omp also runs `notify-send` itself. To get only the
  retmux notification, turn that off in omp or start omp with
  `PI_NO_DESKTOP_NOTIFY=1`.

With `set -s focus-events on`, a client counts only while its terminal has the
focus. While you work in another application, you also get a notice for an
agent in the current window, and the agent stays `done` until you come back.
The terminal must report its focus.

The user hooks `@agent-done` and `@agent-blocked` run on each notice,
whatever `@agents-notify` is. They run for the pane of the agent, with the
formats `hook_agent_name`, `hook_agent_state`, `hook_pane`, `hook_window`,
`hook_window_index`, `hook_session` and `hook_session_name`.
`wait-for -E @agent-done` waits for the next one.

## Programs that report their state

A program can say its own state with the Program Status protocol (OSC 7501):
`state=` with `working`, `blocked`, `done`, `error`, `idle` or `clear`, and
`app=NAME`. omp, Antigravity and Claude Code do this. A pane that gets such a
report is an agent pane with that state, whatever the name of its program. The
signs on the screen and the bell do not change a reported state, and
`state=clear` gives the pane back to the guess.

The name from `app=` stays: the name of the process that retmux finds later
does not replace it. A known alias shows as the main name of the agent: Claude
Code reports `app=claude-code`, and the agent is `claude`, as the guess from
the process. The same name is in the sidebar, in `#{hook_agent_name}` and in
`@persist-NAME-command`.

A program can ask `OSC 7501 ; ?`, and retmux answers with the same sequence,
so the program knows that it must report. Antigravity asks at the start and
reports only after the reply.

The record of a program goes when the program ends and the shell is in front
of the terminal again. A `done` state that you have not seen stays until you
look at the pane. retmux ignores a report with an `id` (a child record), and
for now it ignores `kind`, `progress`, `title` and `msg`.

## How retmux finds agents

A pane is an agent pane if its foreground job runs a known agent: the agents
that herdr knows (for example `claude`, `codex`, `gemini`, `opencode`, `agy`
for Antigravity, `omp` for Oh My Pi, `pi`, `cursor-agent`, `copilot`, `amp`,
`qwen`), and `aider`, `goose` and `crush`. `@agents-names` adds names. retmux
also finds an agent that runs under `node`, `bun`, `npx`, `bunx`, `python`
or a shell, or that a launcher script starts. An argument of another program
is not an agent: `ssh hermes` is not the agent `hermes`. On Linux it reads
`/proc` (at most 32 processes of the job); on macOS it uses `libproc` and
`sysctl`. A program that has exited is not an agent, also while its parent
has not yet read its exit status (a zombie): it can write its last output as
it exits.

### Runs for one prompt

A shell function can run an agent for one prompt, for example
`msg=$(claude --print "write a commit message")`. The agent prints its answer
and ends. `@agents-ignore` leaves out such runs: the pane does not become an
agent pane, not from its output, and not from a hook of the agent
(`set-agent-state` with a state). `set-agent-state -i` fails with
`no agent in pane`.

The option is a list of entries with commas between them. An entry is the name
of an agent and words. retmux leaves out an agent when an entry has its name,
and each word of the entry is a word of its command line. The words must be
equal: `claude --print` does not match `--print=x`. An entry with only a name
leaves out each run of that agent. The default is:

```text
claude -p, claude --print, codex exec, codex e, codex review, gemini -p,
gemini --prompt, agy -p, agy --print, agy --prompt, opencode run, pi -p,
pi --print, omp -p, omp --print, cursor-agent -p, cursor-agent --print,
qwen -p, qwen --prompt, copilot -p, copilot --prompt, goose run, crush run,
aider -m, aider --message, amp -x, amp --execute, droid exec
```

A value that you set replaces the default. To add an entry, write the default
and your entry. `set -gu @agents-ignore` gives the default back, and
`set -g @agents-ignore ''` leaves out nothing. A change takes effect at the
next check of a pane.

retmux reads the command line of an agent only when an entry has its name.
When that program waits for the disk, retmux does not read it, because the
read can stop retmux. Such a check does not decide: the pane does not become
an agent pane, and an agent pane stays one. A hook report at that time is
lost; the next report or output gives the state.

The first agent that retmux finds in the job decides. It looks at the leader of
the job first, so an interactive agent that runs `claude -p` as a tool is still
an agent. A word inside one argument does not count: in
`sh -c "claude -p x"`, the shell has the argument `claude -p x`, and the run is
not left out.

The state comes from signs that an agent shows on the screen. Output alone
does not change the state, because clocks, countdowns and redraws write
output while an agent does nothing. retmux looks for the signs once a second:

- A spinner at the start of the pane title, an OSC 9;4 progress bar, or text
  such as `esc to interrupt` or `Working...` at the bottom of the screen make
  the state `working`.
- A permission dialog at the bottom of the screen, or a bell, makes it
  `blocked`.
- When the signs of work have been gone for 3 seconds, the state is `done`,
  or `idle` if a client with the focus shows the pane (see "Notifications").
- An agent that shows none of these signs stays `idle`.

This is a guess. For exact states, an agent can report its true state from
its hooks with `retmux set-agent-state -t "$TMUX_PANE" STATE`, where the state
is `working`, `blocked`, `done` or `idle`. `none` stops the reports, so retmux
guesses again. Always give `-t "$TMUX_PANE"`. Without it, the command acts on
the active pane of the current window, as tmux commands do.

## The session ID

`retmux set-agent-state -t "$TMUX_PANE" -i ID [STATE]` records the session ID
of the agent of a pane, the ID of its conversation. With
[automatic save and restore](persist.md), retmux starts the agent again in the
same conversation after a restart of the server.

- `-i` can come without a state word. Then it does not change how retmux gets
  the state: a reported state turns screen guessing off for good, and `-i`
  alone must not do that.
- A new `-i` replaces the old ID. A fork or a `/clear` gives a new ID.
- The ID is tied to the foreground job of the pane at the time of the call.
  When another job is in front, the ID goes.
- An ID must be 1 to 256 bytes of letters, digits and `. _ : / = -`. Another ID
  is the error `invalid session id: ID`, and nothing changes.
- A pane with no agent: if the program in front is a known agent, the pane
  becomes an agent pane. Else the command fails with `no agent in pane`.

`#{pane_agent_session}` shows the ID. Claude Code, Codex, pi, omp, Gemini CLI,
Antigravity CLI and opencode can report it by themselves with the files in
`contrib/agents/`. `retmux setup-agents` installs them; see [the section "How
an agent tells its ID"](persist.md#how-an-agent-tells-its-id) of the persist
page.

## Example

An example `~/.config/retmux/retmux.conf`:

```text
set -g @agents-width 36                 # the most columns of the sidebar
set -g @agents-rows 3                   # rows of an agent: 1, 2 (default) or 3
set -g @agents-sidebar agents           # open the sidebar while an agent runs
set -g @agents-icons nerd                # Nerd Font icons, or @agents-icon-STATE text
set -g @agents-names 'my-agent'         # more program names of agents
set -g @agents-ignore 'claude -p, claude --print, my-agent --batch'  # runs that are not agents
set -g @agents-notify system            # notify-send from the server
set -g @agents-current-style 'bg=#6272a4,fg=#f8f8f2'  # the mark of the current agent
set -g @agents-colour-done brightgreen  # also -working, -blocked, -idle
set -g @agents-branch-style 'fg=#bd93f9'  # also @agents-session-style, @agents-window-style
set -g window-status-format '#I:#W#{?window_agent_state, [#{window_agent_state}],}'
bind N next-agent
bind P previous-agent
set-hook -g @agent-done 'run-shell -b "echo #{q:hook_agent_name} done >> ~/agents.log"'
```

For Claude Code, add these hooks to `~/.claude/settings.json`:

```json
{
  "hooks": {
    "UserPromptSubmit": [{"hooks": [{"type": "command", "command": "[ -z \"$TMUX_PANE\" ] || retmux set-agent-state -t \"$TMUX_PANE\" working"}]}],
    "PreToolUse": [{"hooks": [{"type": "command", "command": "[ -z \"$TMUX_PANE\" ] || retmux set-agent-state -t \"$TMUX_PANE\" working"}]}],
    "Notification": [{"hooks": [{"type": "command", "command": "[ -z \"$TMUX_PANE\" ] || retmux set-agent-state -t \"$TMUX_PANE\" blocked"}]}],
    "Stop": [{"hooks": [{"type": "command", "command": "[ -z \"$TMUX_PANE\" ] || retmux set-agent-state -t \"$TMUX_PANE\" done"}]}]
  }
}
```
