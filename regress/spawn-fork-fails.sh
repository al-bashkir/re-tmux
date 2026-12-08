#!/bin/sh

# When the server cannot fork (the process limit is reached), split-window,
# respawn-pane and respawn-window report the error of the fork, and the panes
# of the window stay as they were: a new pane that could not start is taken
# out of the window again.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

command -v prlimit >/dev/null 2>&1 || { echo "no prlimit, skipped"; exit 0; }

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# fails WHAT WANT ARGS...: the command fails with an error that starts with WANT.
fails()
{
	what=$1
	want=$2
	shift 2
	out=$($TMUX "$@" 2>&1) && fail "$what: no error"
	case "$out" in
	"$want"*) ;;
	*) fail "$what: got '$out', want '$want...'" ;;
	esac
}

# panes: the number of panes of each window.
panes() { $TMUX list-windows -F '#{window_index}:#{window_panes}' | tr '\n' ' '; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX neww -d -t:1 'sleep 100' || fail "new-window failed"
pid=$($TMUX display -p '#{pid}')
[ -d /proc/$pid/fd ] || { echo "no /proc, skipped"; $TMUX kill-server; exit 0; }
prlimit --pid "$pid" --nproc=1: || { echo "prlimit failed, skipped"; $TMUX kill-server; exit 0; }

[ "$(panes)" = "0:1 1:1 " ] || fail "panes at the start: $(panes)"

fails "split-window" "create pane failed: fork failed: " splitw -d -t:0
[ "$(panes)" = "0:1 1:1 " ] || fail "split-window: panes: $(panes)"
fails "split-window -h" "create pane failed: fork failed: " splitw -d -h -t:1.0 'sleep 100'
[ "$(panes)" = "0:1 1:1 " ] || fail "split-window -h: panes: $(panes)"

fails "respawn-pane" "respawn pane failed: fork failed: " respawnp -k -t:0.0 'sleep 100'
[ "$(panes)" = "0:1 1:1 " ] || fail "respawn-pane: panes: $(panes)"
fails "respawn-window" "respawn window failed: fork failed: " respawnw -k -t:1 'sleep 100'
[ "$(panes)" = "0:1 1:1 " ] || fail "respawn-window: panes: $(panes)"

# The server still answers.
[ "$($TMUX display -p '#{session_windows}')" = 2 ] || fail "the server does not answer"

$TMUX kill-server 2>/dev/null
exit 0
