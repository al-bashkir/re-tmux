#!/bin/sh

# new-window, respawn-pane and respawn-window with -E make an empty pane (no
# process, no tty). A command with new-window -E is an error. Respawning an
# empty pane with a command starts the process; respawn -E -k stops the
# process of a pane; the server keeps running.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
sleep 0.3

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# tty ID: the tty of a pane, empty for an empty pane.
tty() { $TMUX display -p -t "$1" '#{pane_tty}'; }
pid() { $TMUX display -p -t "$1" '#{pane_pid}'; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1

# new-window -E.
id=$($TMUX new-window -E -d -P -F '#{pane_id}') || fail "new-window -E"
[ -n "$id" ] && [ -z "$(tty "$id")" ] || fail "new-window -E has a tty: '$(tty "$id")'"
out=$($TMUX new-window -E -d 'sleep 100' 2>&1) && fail "new-window -E with a command"
[ "$out" = "command cannot be given for empty pane" ] || fail "new-window -E command: '$out'"
id2=$($TMUX new-window -E -d -P -F '#{pane_id}' '') || fail "new-window -E ''"
[ -z "$(tty "$id2")" ] || fail "new-window -E '' has a tty"
[ "$($TMUX list-windows | wc -l)" -eq 3 ] || fail "windows: $($TMUX list-windows | wc -l)"

# respawn-pane of an empty pane: empty again, then with a command.
$TMUX respawn-pane -E -t "$id" || fail "respawn-pane -E of an empty pane"
[ -z "$(tty "$id")" ] || fail "respawn-pane -E: tty '$(tty "$id")'"
$TMUX respawn-pane -t "$id" 'sleep 100' || fail "respawn-pane of an empty pane"
[ -n "$(tty "$id")" ] || fail "respawn-pane after -E: no tty"

# respawn-pane -E -k stops the process.
p=$(pid "$id")
[ -n "$p" ] && kill -0 "$p" 2>/dev/null || fail "no process: '$p'"
$TMUX respawn-pane -E -k -t "$id" || fail "respawn-pane -E -k"
sleep 1
! kill -0 "$p" 2>/dev/null || fail "process $p still running"
[ -z "$(tty "$id")" ] || fail "respawn-pane -E -k: old tty '$(tty "$id")'"

# The same for respawn-window.
$TMUX respawn-window -t "$id2" 'sleep 100' || fail "respawn-window"
[ -n "$(tty "$id2")" ] || fail "respawn-window: no tty"
p=$(pid "$id2")
[ -n "$p" ] && kill -0 "$p" 2>/dev/null || fail "no process in window: '$p'"
$TMUX respawn-window -E -k -t "$id2" || fail "respawn-window -E"
sleep 1
! kill -0 "$p" 2>/dev/null || fail "window process $p still running"

# The server is running and the first window can be used.
$TMUX display-message -p ok >/dev/null || fail "server stopped"
$TMUX split-window -d -t %0 'sleep 100' || fail "split-window"

$TMUX kill-server 2>/dev/null
exit 0
